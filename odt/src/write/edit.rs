//! The definition of a named style of an odt that was read, when its `StyleInfo::look`, `para`,
//! `based_on` or `next` were changed after reading.
//!
//! The definition is kept as the file has it (`StyleInfo::odf`). What the model holds of it is
//! the layered properties (see `layers.rs` of the reader); the rest of the element stays. A style
//! whose model is as it was read is written as it stands. A changed property is put into the
//! element, so that it wins over what the element said: its attributes are replaced (or taken
//! out, when the model no longer states the property).

use typeset::{StyleInfo, StyleLook, StyleParaLook};

use super::{hex, pt, text_align, twips};
use crate::xml::{self, Kid, Node};

/// The definition of `si` written for the model it has now
pub(crate) fn definition(si: &StyleInfo, xml: &str, read_look: &StyleLook, read_para: &StyleParaLook) -> String {
    let parent_now = si.based_on.as_deref();
    let tree = xml::parse(xml);
    let Some(style) = tree.nodes().next() else { return xml.to_string() };
    let was = (style.attr("style:parent-style-name").filter(|v| !v.is_empty()), style.attr("style:next-style-name").filter(|v| !v.is_empty()));
    let unchanged = si.look == *read_look && si.para == *read_para && was == (parent_now, si.next.as_deref());
    if unchanged {
        return xml.to_string();
    }
    let mut style = style.clone();
    set_attr(&mut style, "style:parent-style-name", parent_now.map(str::to_string));
    set_attr(&mut style, "style:next-style-name", si.next.clone());
    if si.kind == "paragraph" && si.para != *read_para {
        let node = props_node(&mut style, "style:paragraph-properties");
        para_edit(node, read_para, &si.para);
    }
    if si.look != *read_look {
        let node = props_node(&mut style, "style:text-properties");
        look_edit(node, read_look, &si.look);
    }
    style.to_xml()
}

fn set_attr(n: &mut Node, key: &str, value: Option<String>) {
    n.attrs.retain(|(k, _)| k != key);
    if let Some(v) = value {
        n.attrs.push((key.to_string(), v));
    }
}

/// The properties element of a group in a style, made if the style has none (the paragraph
/// properties stand before the text properties)
fn props_node<'a>(style: &'a mut Node, name: &str) -> &'a mut Node {
    if !style.kids.iter().any(|k| matches!(k, Kid::Node(n) if n.name == name)) {
        let at = if name == "style:paragraph-properties" {
            style.kids.iter().position(|k| matches!(k, Kid::Node(n) if n.name == "style:text-properties")).unwrap_or(style.kids.len())
        } else {
            style.kids.len()
        };
        style.kids.insert(at, Kid::Node(Node { name: name.to_string(), ..Default::default() }));
    }
    style
        .kids
        .iter_mut()
        .find_map(|k| match k {
            Kid::Node(n) if n.name == name => Some(n),
            _ => None,
        })
        .expect("just made")
}

fn put(n: &mut Node, key: &str, value: String) {
    set_attr(n, key, Some(value));
}

fn drop_keys(n: &mut Node, keys: &[&str]) {
    n.attrs.retain(|(k, _)| !keys.contains(&k.as_str()));
}

fn para_edit(n: &mut Node, was: &StyleParaLook, now: &StyleParaLook) {
    if was.align != now.align {
        drop_keys(n, &["fo:text-align", "fo:text-align-last"]);
        if let Some(a) = now.align {
            put(n, "fo:text-align", text_align(a).to_string());
            if a == typeset::Align::Distribute {
                put(n, "fo:text-align-last", "justify".to_string());
            }
        }
    }
    if was.space_before_pt != now.space_before_pt {
        drop_keys(n, &["fo:margin-top"]);
        if let Some(v) = now.space_before_pt {
            put(n, "fo:margin-top", pt(v));
        }
    }
    if was.space_after_pt != now.space_after_pt {
        drop_keys(n, &["fo:margin-bottom"]);
        if let Some(v) = now.space_after_pt {
            put(n, "fo:margin-bottom", pt(v));
        }
    }
    if was.line_spacing != now.line_spacing || was.line_pt != now.line_pt {
        drop_keys(n, &["fo:line-height", "style:line-height-at-least"]);
        match (now.line_pt, now.line_spacing) {
            (Some((v, true)), _) => put(n, "fo:line-height", pt(v)),
            (Some((v, false)), _) => put(n, "style:line-height-at-least", pt(v)),
            (None, Some(s)) => put(n, "fo:line-height", format!("{}%", (s * 100.0).round())),
            (None, None) => {}
        }
    }
    // The line breaking rules (items of their own)
    for (a, b, key, yes, no) in [
        (was.flags.kinsoku, now.flags.kinsoku, "style:line-break", "strict", "normal"),
        (was.flags.overflow_punct, now.flags.overflow_punct, "style:punctuation-wrap", "hanging", "simple"),
        (was.no_grid, now.no_grid, "style:snap-to-layout-grid", "false", "true"),
    ] {
        if a != b {
            drop_keys(n, &[key]);
            if let Some(v) = b {
                put(n, key, if v { yes } else { no }.to_string());
            }
        }
    }
    if (was.auto_space_de, was.auto_space_dn) != (now.auto_space_de, now.auto_space_dn) {
        drop_keys(n, &["style:text-autospace"]);
        match (now.auto_space_de, now.auto_space_dn) {
            (Some(false), Some(false)) => put(n, "style:text-autospace", "none".into()),
            (Some(_), Some(_)) => put(n, "style:text-autospace", "ideograph-alpha".into()),
            _ => {}
        }
    }
    // The borders and the room inside them are one item: all of it is written again
    if was.border != now.border {
        n.attrs.retain(|(k, _)| !(k.starts_with("fo:border") || k.starts_with("fo:padding") || k.starts_with("style:border-line-width") || k.starts_with("style:shadow")));
        if let Some(b) = &now.border {
            let a = super::text::border_attrs(b);
            if a.is_empty() {
                put(n, "fo:border", "none".into());
            }
            for (k, v) in a {
                put(n, &k, v);
            }
        }
    }
    // The tab stops are a list in an element of their own
    if was.tab_stops != now.tab_stops {
        n.kids.retain(|k| !matches!(k, Kid::Node(c) if c.name == "style:tab-stops"));
        let xml_tabs = super::text::tab_stops_xml(&now.tab_stops);
        if let Some(t) = xml::parse(&xml_tabs).nodes().next() {
            n.kids.push(Kid::Node(t.clone()));
        }
    }
    for (a, b, key) in [
        (was.left_twips, now.left_twips, "fo:margin-left"),
        (was.right_twips, now.right_twips, "fo:margin-right"),
        (was.first_line_twips, now.first_line_twips, "fo:text-indent"),
    ] {
        if a != b {
            // (an indent in characters is the same item)
            let in_chars = crate::styles::CHAR_INDENTS.iter().find(|(_, fo)| *fo == key).map_or(key, |c| c.0);
            drop_keys(n, &[key, in_chars]);
            if let Some(v) = b {
                put(n, key, twips(v));
            }
        }
    }
}

fn look_edit(n: &mut Node, was: &StyleLook, now: &StyleLook) {
    for (a, b, key) in [(was.bold, now.bold, "fo:font-weight"), (was.bold_asian, now.bold_asian, "style:font-weight-asian")] {
        if a != b {
            drop_keys(n, &[key]);
            if let Some(v) = b {
                put(n, key, if v { "bold" } else { "normal" }.to_string());
            }
        }
    }
    for (a, b, key) in [(was.italic, now.italic, "fo:font-style"), (was.italic_asian, now.italic_asian, "style:font-style-asian")] {
        if a != b {
            drop_keys(n, &[key]);
            if let Some(v) = b {
                put(n, key, if v { "italic" } else { "normal" }.to_string());
            }
        }
    }
    if was.underline != now.underline {
        drop_keys(n, &["style:text-underline-style", "style:text-underline-width", "style:text-underline-color"]);
        match now.underline {
            Some(true) => {
                put(n, "style:text-underline-style", "solid".into());
                put(n, "style:text-underline-width", "auto".into());
                put(n, "style:text-underline-color", "font-color".into());
            }
            Some(false) => put(n, "style:text-underline-style", "none".into()),
            None => {}
        }
    }
    if was.strike != now.strike {
        drop_keys(n, &["style:text-line-through-style", "style:text-line-through-type"]);
        match now.strike {
            Some(true) => {
                put(n, "style:text-line-through-style", "solid".into());
                put(n, "style:text-line-through-type", "single".into());
            }
            Some(false) => put(n, "style:text-line-through-style", "none".into()),
            None => {}
        }
    }
    for (a, b, key) in [(was.size_pt, now.size_pt, "fo:font-size"), (was.size_asian_pt, now.size_asian_pt, "style:font-size-asian")] {
        if a != b {
            drop_keys(n, &[key]);
            if let Some(v) = b {
                put(n, key, pt(v));
            }
        }
    }
    if was.color != now.color {
        drop_keys(n, &["fo:color"]);
        if let Some(c) = &now.color {
            put(n, "fo:color", hex(c));
        }
    }
    // The language of Western and of East Asian text: a tag and the country
    for (a, b, lk, ck) in [(&was.lang, &now.lang, "fo:language", "fo:country"), (&was.lang_asian, &now.lang_asian, "style:language-asian", "style:country-asian")] {
        if a != b {
            drop_keys(n, &[lk, ck]);
            if let Some(tag) = b {
                match tag.split_once('-') {
                    Some((l, c)) => {
                        put(n, lk, l.to_string());
                        put(n, ck, c.to_string());
                    }
                    None => put(n, lk, tag.clone()),
                }
            }
        }
    }
    // The faces are written as families here; the writer declares them when the style goes out
    for (a, b, key, family) in [
        (&was.font_latin, &now.font_latin, "style:font-name", "fo:font-family"),
        (&was.font, &now.font, "style:font-name-asian", "style:font-family-asian"),
    ] {
        if a != b {
            drop_keys(n, &[key, family]);
            if let Some(f) = b.as_ref().filter(|f| !f.is_empty()) {
                put(n, key, f.clone());
            }
        }
    }
}

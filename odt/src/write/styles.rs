//! The named styles of a document that was not read from an odt (a docx, an .adoc turned into a
//! model): its `Document::styles` are written as named styles of the odt, under the names
//! LibreOffice gives them when it opens a docx, and its paragraphs and runs stand on them
//! (`para`, `span_style`).
//!
//! The model holds the properties a style states in `StyleLook` and `StyleParaLook` (those a
//! docx states and the model knows). A style is written with its own properties only; a
//! paragraph is written over the style it names, with what the composed paragraph says that the
//! style (and the document's defaults) do not. The names were taken from what LibreOffice 25.2
//! writes for a docx with the built-in styles of Word.

use std::rc::Rc;

use typeset::{CharFormat, Paragraph, Run, StyleInfo, StyleLook, StyleParaLook};

use super::text::{Attrs, ParaBase, RunBase, Skip};
use super::{esc, W};

/// The name LibreOffice shows for a built-in style of Word (by its `w:name` in lower case)
fn builtin_display(kind: &str, docx_name: &str) -> Option<&'static str> {
    const PARA: &[(&str, &str)] = &[
        ("heading 1", "Heading 1"),
        ("heading 2", "Heading 2"),
        ("heading 3", "Heading 3"),
        ("heading 4", "Heading 4"),
        ("heading 5", "Heading 5"),
        ("heading 6", "Heading 6"),
        ("heading 7", "Heading 7"),
        ("heading 8", "Heading 8"),
        ("heading 9", "Heading 9"),
        ("title", "Title"),
        ("subtitle", "Subtitle"),
        ("list", "List"),
        ("list bullet", "List 1"),
        ("list bullet 2", "List 2"),
        ("list bullet 3", "List 3"),
        ("list number", "Numbering 1"),
        ("list number 2", "Numbering 2"),
        ("list number 3", "Numbering 3"),
        ("list paragraph", "List Paragraph"),
        ("quote", "Quote"),
        ("intense quote", "Intense Quote"),
        ("caption", "Caption"),
        ("header", "Header"),
        ("footer", "Footer"),
        ("footnote text", "Footnote"),
        ("endnote text", "Endnote"),
        ("toc 1", "Contents 1"),
        ("toc 2", "Contents 2"),
        ("toc 3", "Contents 3"),
        ("toc heading", "Contents Heading"),
        ("body text", "Text body"),
        ("body text indent", "Text body indent"),
        ("plain text", "Plain Text"),
        ("no spacing", "No Spacing"),
        ("index 1", "Index 1"),
        ("index 2", "Index 2"),
        ("table of figures", "Figure Index 1"),
        ("envelope address", "Addressee"),
        ("closing", "Appendix"),
    ];
    const CHAR: &[(&str, &str)] = &[
        ("hyperlink", "Internet link"),
        ("followedhyperlink", "Visited Internet Link"),
        ("strong", "Strong Emphasis"),
        ("footnote reference", "Footnote Symbol"),
        ("endnote reference", "Endnote Symbol"),
        ("page number", "Page Number"),
        ("line number", "Line numbering"),
    ];
    let table = if kind == "character" { CHAR } else { PARA };
    let key = docx_name.to_ascii_lowercase();
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// The name of a style as ODF writes it: a letter or digit stays, any other character is its
/// hex code between underscores (`Heading 1` is `Heading_20_1`)
fn encode_name(display: &str) -> String {
    let mut s = String::new();
    for c in display.chars() {
        if c.is_alphanumeric() || c == '-' {
            s.push(c);
        } else {
            s.push_str(&format!("_{:x}_", c as u32));
        }
    }
    s
}

/// `style:name` and `style:display-name` of a style of the model
pub(crate) fn odt_names(s: &StyleInfo) -> (String, Option<String>) {
    let display = if s.default && s.kind == "paragraph" { "Standard".to_string() } else { builtin_display(&s.kind, &s.name).map_or_else(|| s.name.clone(), str::to_string) };
    // (The default paragraph style of an odt is called Standard in its file)
    let name = if display == "Standard" { "Standard".to_string() } else { encode_name(&display) };
    let shown = (display != name).then_some(display);
    (name, shown)
}

impl W<'_> {
    fn all_styles(&self) -> impl Iterator<Item = &StyleInfo> {
        self.doc.styles.iter().chain(self.doc.styles_new.iter())
    }

    fn docx_find(&self, id: &str, kind: &str) -> Option<&StyleInfo> {
        self.all_styles().find(|s| s.id == id && s.kind == kind)
    }

    /// The named style a paragraph of a docx stands on: the style it names or, if it names
    /// none, the default paragraph style (or, for a heading with no name, the style of Word for
    /// that level)
    pub(crate) fn docx_para_style(&self, p: &Paragraph) -> Option<&StyleInfo> {
        if let Some(id) = &p.style_id {
            return self.docx_find(id, "paragraph");
        }
        if let typeset::ParaStyle::Heading(n) = p.style {
            let want = format!("heading {n}");
            if let Some(s) = self.all_styles().find(|s| s.kind == "paragraph" && s.name.eq_ignore_ascii_case(&want)) {
                return Some(s);
            }
        }
        self.all_styles().find(|s| s.default && s.kind == "paragraph")
    }

    /// The id of the docx style that is written under this name in the odt
    pub(crate) fn docx_id_of(&self, name: &str) -> Option<String> {
        self.all_styles().find(|s| odt_names(s).0 == name).map(|s| s.id.clone())
    }

    /// The name in the odt of the docx style that this id is (or none)
    pub(crate) fn docx_name(&self, id: &str, kind: &str) -> Option<String> {
        self.docx_find(id, kind).map(|s| odt_names(s).0)
    }

    /// The look of a style and the styles it is built on, from the oldest down
    fn docx_merged(&self, id: &str) -> (StyleLook, StyleParaLook) {
        self.doc.style_bundle(id).unwrap_or_default()
    }

    /// The paragraph a docx style makes (with what the document's defaults give where it is
    /// silent), in the terms of the paragraph writer
    fn docx_virtual_para(&self, pl: &StyleParaLook) -> Paragraph {
        let d = self.doc;
        let mut p = Paragraph::default();
        let align = pl.align.or(d.align);
        if let Some(a) = align {
            p.align = a;
            p.align_explicit = true;
        }
        if let Some(v) = pl.space_before_pt {
            p.space_before_pt = v;
            p.before_explicit = true;
        }
        if let Some(v) = pl.space_after_pt.or(d.space_after_pt) {
            p.space_after_pt = v;
            p.after_explicit = true;
        }
        p.line_pt = pl.line_pt;
        if pl.line_pt.is_none() {
            if let Some(l) = pl.line_spacing.or(d.line_spacing) {
                p.line_spacing = l;
            }
        }
        if let Some(v) = pl.left_twips {
            p.left_twips = v;
            p.indent_explicit = true;
        }
        if let Some(v) = pl.right_twips {
            p.right_twips = v;
        }
        if let Some(v) = pl.first_line_twips {
            p.first_line_twips = v;
            p.indent_explicit = true;
        }
        p.tab_stops = pl.tab_stops.clone();
        p.keep_next = pl.keep_next;
        p.keep_lines = pl.keep_lines;
        p.widow_control = pl.widow_control;
        p.contextual_spacing = pl.contextual_spacing;
        p.auto_space_de = pl.auto_space_de;
        p.auto_space_dn = pl.auto_space_dn;
        p.flags = pl.flags;
        if let Some(b) = pl.border {
            p.border = b;
        }
        p.shade = pl.shade.clone();
        p
    }

    /// The run a docx style makes for Western or East Asian text
    fn docx_virtual_run(&self, lk: &StyleLook, asian: bool) -> Run {
        let d = self.doc;
        let font = if asian { lk.font.clone().or_else(|| d.font.clone()) } else { lk.font_latin.clone().or_else(|| lk.font.clone()).or_else(|| d.font_latin.clone()).or_else(|| d.font.clone()) };
        Run {
            text: String::new(),
            size_pt: lk.size_pt.or(d.size_pt),
            font,
            fmt: CharFormat {
                bold: lk.bold == Some(true),
                italic: lk.italic == Some(true),
                underline: lk.underline == Some(true),
                strike: lk.strike == Some(true),
                caps: lk.caps == Some(true),
                color: lk.color.clone().or_else(|| d.color.clone()),
                spacing_pt: lk.spacing_pt.unwrap_or(0.0),
                ..Default::default()
            },
        }
    }

    /// What a docx paragraph style says (and the document's defaults under it)
    pub(crate) fn docx_para_base(&mut self, id: &str) -> Rc<ParaBase> {
        let (_, pl) = self.docx_merged(id);
        let virt = self.docx_virtual_para(&pl);
        let (attrs, tabs, _) = self.para_attrs(&virt, Skip::default(), false, true);
        Rc::new(ParaBase { attrs, tabs, reset: false, layered: false, current: Vec::new() })
    }

    /// What a docx paragraph style and character style say for the text of a run
    pub(crate) fn docx_run_base(&mut self, para: &str, chars: Option<&str>) -> Rc<RunBase> {
        let (mut lk, _) = self.docx_merged(para);
        if let Some(c) = chars {
            let (cl, _) = self.docx_merged(c);
            lk = StyleLook {
                bold: cl.bold.or(lk.bold),
                italic: cl.italic.or(lk.italic),
                underline: cl.underline.or(lk.underline),
                strike: cl.strike.or(lk.strike),
                size_pt: cl.size_pt.or(lk.size_pt),
                color: cl.color.or(lk.color),
                font: cl.font.or(lk.font),
                font_latin: cl.font_latin.or(lk.font_latin),
                caps: cl.caps.or(lk.caps),
                spacing_pt: cl.spacing_pt.or(lk.spacing_pt),
                ..lk
            };
        }
        let (lat, asian_look) = (self.docx_virtual_run(&lk, false), self.docx_virtual_run(&lk, true));
        Rc::new(RunBase { latin: self.run_attrs(&lat, true, false, false), asian: self.run_attrs(&asian_look, false, true, false) })
    }

    /// The definitions of the styles of a docx, as named styles of the odt
    pub(crate) fn docx_defs(&mut self, have: &mut std::collections::BTreeSet<(&'static str, String)>) -> String {
        let styles: Vec<StyleInfo> = self.all_styles().filter(|s| matches!(s.kind.as_str(), "paragraph" | "character") && !s.name.eq_ignore_ascii_case("Default Paragraph Font")).cloned().collect();
        let mut out = String::new();
        let mut seen: Vec<String> = Vec::new();
        for s in &styles {
            let (name, shown) = odt_names(s);
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            let family = if s.kind == "paragraph" { "paragraph" } else { "text" };
            have.insert((family, name.clone()));
            let mut x = format!(r#"<style:style style:name="{}""#, esc(&name));
            if let Some(d) = &shown {
                x.push_str(&format!(r#" style:display-name="{}""#, esc(d)));
            }
            x.push_str(&format!(r#" style:family="{family}""#));
            let parent = s.based_on.as_deref().filter(|b| !self.docx_find(b, &s.kind).is_some_and(|p| p.name.eq_ignore_ascii_case("Default Paragraph Font"))).and_then(|b| self.docx_name(b, &s.kind));
            let parent = parent.or_else(|| (s.kind == "paragraph" && name != "Standard" && self.docx_find_default().is_some()).then(|| "Standard".to_string()));
            if let Some(p) = parent.filter(|p| *p != name) {
                x.push_str(&format!(r#" style:parent-style-name="{}""#, esc(&p)));
            }
            if let Some(n) = s.next.as_deref().and_then(|n| self.docx_name(n, &s.kind)) {
                x.push_str(&format!(r#" style:next-style-name="{}""#, esc(&n)));
            }
            let level = s.outline.or_else(|| s.name.to_ascii_lowercase().strip_prefix("heading ").and_then(|n| n.parse::<u8>().ok()));
            if let (Some(l), "paragraph") = (level, s.kind.as_str()) {
                x.push_str(&format!(r#" style:default-outline-level="{l}" style:list-style-name="""#));
            }
            x.push('>');
            if s.kind == "paragraph" {
                let virt = self.docx_own_para(&s.para);
                let (a, tabs, _) = self.para_attrs(&virt, Skip::default(), false, true);
                x.push_str(&props_element("paragraph", &a, &tabs));
            }
            let t = self.docx_own_text(&s.look);
            let t = self.run_attrs_xml(&t);
            if !t.is_empty() {
                x.push_str(&format!("<style:text-properties{t}/>"));
            }
            x.push_str("</style:style>");
            out.push_str(&x);
        }
        out
    }

    fn docx_find_default(&self) -> Option<&StyleInfo> {
        self.all_styles().find(|s| s.default && s.kind == "paragraph")
    }

    /// The paragraph a style makes of the properties it states itself
    pub(crate) fn docx_own_para(&self, pl: &StyleParaLook) -> Paragraph {
        let mut p = Paragraph::default();
        if let Some(a) = pl.align {
            p.align = a;
            p.align_explicit = true;
        }
        if let Some(v) = pl.space_before_pt {
            p.space_before_pt = v;
            p.before_explicit = true;
        }
        if let Some(v) = pl.space_after_pt {
            p.space_after_pt = v;
            p.after_explicit = true;
        }
        p.line_pt = pl.line_pt;
        if pl.line_pt.is_none() {
            if let Some(l) = pl.line_spacing {
                p.line_spacing = l;
            }
        }
        if let Some(v) = pl.left_twips {
            p.left_twips = v;
            p.indent_explicit = true;
        }
        if let Some(v) = pl.right_twips {
            p.right_twips = v;
        }
        if let Some(v) = pl.first_line_twips {
            p.first_line_twips = v;
            p.indent_explicit = true;
        }
        p.tab_stops = pl.tab_stops.clone();
        p.keep_next = pl.keep_next;
        p.keep_lines = pl.keep_lines;
        p.widow_control = pl.widow_control;
        p.contextual_spacing = pl.contextual_spacing;
        p.auto_space_de = pl.auto_space_de;
        p.auto_space_dn = pl.auto_space_dn;
        p.flags = pl.flags;
        if let Some(b) = pl.border {
            p.border = b;
        }
        p.shade = pl.shade.clone();
        p
    }

    /// The text properties a style states itself (a switched-off one is stated too)
    fn docx_own_text(&self, lk: &StyleLook) -> Attrs {
        let mut a: Attrs = Vec::new();
        let mut put = |k: &str, v: String| a.push((k.to_string(), v));
        if let Some(sz) = lk.size_pt {
            put("fo:font-size", super::pt(sz));
            put("style:font-size-asian", super::pt(sz));
        }
        if let Some(f) = lk.font_latin.as_ref().or(lk.font.as_ref()) {
            put("style:font-name", f.clone());
        }
        if let Some(f) = &lk.font {
            put("style:font-name-asian", f.clone());
        }
        if let Some(b) = lk.bold {
            let v = if b { "bold" } else { "normal" };
            put("fo:font-weight", v.into());
            put("style:font-weight-asian", v.into());
        }
        if let Some(i) = lk.italic {
            let v = if i { "italic" } else { "normal" };
            put("fo:font-style", v.into());
            put("style:font-style-asian", v.into());
        }
        match lk.underline {
            Some(true) => {
                put("style:text-underline-style", "solid".into());
                put("style:text-underline-width", "auto".into());
                put("style:text-underline-color", "font-color".into());
            }
            Some(false) => put("style:text-underline-style", "none".into()),
            None => {}
        }
        match lk.strike {
            Some(true) => {
                put("style:text-line-through-style", "solid".into());
                put("style:text-line-through-type", "single".into());
            }
            Some(false) => put("style:text-line-through-style", "none".into()),
            None => {}
        }
        if let Some(c) = lk.caps {
            put("fo:text-transform", if c { "uppercase" } else { "none" }.into());
        }
        if let Some(c) = &lk.color {
            put("fo:color", super::hex(c));
        } else if lk.color_auto {
            put("style:use-window-font-color", "true".into());
        }
        if let Some(c) = &lk.fill {
            put("fo:background-color", super::hex(c));
        }
        if let Some(s) = lk.spacing_pt {
            put("fo:letter-spacing", super::pt(s));
        }
        a
    }
}

/// `<style:paragraph-properties …>` for the attributes and tab stops, or nothing
pub(crate) fn props_element(kind: &str, a: &Attrs, inner: &str) -> String {
    if a.is_empty() && inner.is_empty() {
        return String::new();
    }
    let mut s = format!("<style:{kind}-properties");
    for (k, v) in a {
        s.push_str(&format!(r#" {k}="{}""#, esc(v)));
    }
    if inner.is_empty() {
        s.push_str("/>");
    } else {
        s.push_str(&format!(">{inner}</style:{kind}-properties>"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_those_libreoffice_gives_a_docx() {
        let st = |name: &str, kind: &str, default: bool| StyleInfo { id: name.replace(' ', ""), name: name.into(), kind: kind.into(), default, ..Default::default() };
        assert_eq!(odt_names(&st("Normal", "paragraph", true)), ("Standard".to_string(), None));
        assert_eq!(odt_names(&st("heading 1", "paragraph", false)), ("Heading_20_1".to_string(), Some("Heading 1".to_string())));
        assert_eq!(odt_names(&st("Title", "paragraph", false)), ("Title".to_string(), None));
        assert_eq!(odt_names(&st("List Bullet", "paragraph", false)), ("List_20_1".to_string(), Some("List 1".to_string())));
        assert_eq!(odt_names(&st("Body Text", "paragraph", false)), ("Text_20_body".to_string(), Some("Text body".to_string())));
        assert_eq!(odt_names(&st("My Own Style", "paragraph", false)), ("My_20_Own_20_Style".to_string(), Some("My Own Style".to_string())));
        assert_eq!(odt_names(&st("Hyperlink", "character", false)), ("Internet_20_link".to_string(), Some("Internet link".to_string())));
        assert_eq!(odt_names(&st("Strong", "character", false)), ("Strong_20_Emphasis".to_string(), Some("Strong Emphasis".to_string())));
        assert_eq!(odt_names(&st("見出し (大)", "paragraph", false)).0, "見出し_20__28_大_29_");
    }
}

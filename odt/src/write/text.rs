//! Paragraphs and their text: `text:p` and `text:h` with their automatic
//! styles, the runs as `text:span`, and the marks inside a line (tabs, line
//! breaks, spaces, page numbers, notes, links, ruby, pictures that stand in
//! the line).
//!
//! **White space.** An odt collapses it (ODF 1.3, 6.1.2): a run of spaces is
//! one space, and none counts at the start of a paragraph or after a tab or a
//! line break. The reader does that, so the writer writes the first space of
//! a run of spaces as a plain space only when a visible character comes
//! before it and something comes after it; the other spaces are `text:s`.

use std::fmt::Write as _;
use std::rc::Rc;

use typeset::{
    BorderPen, FootnoteRef, ListKind, ParaStyle, Paragraph, PenColor, Run, TabKind, TextDir, PAGES_MARK, PAGE_MARK,
};

use super::{esc, hex, pt, text_align, trim, twips, W};

/// Which indents the list level of the paragraph already gives
#[derive(Clone, Copy, Default)]
pub(crate) struct Skip {
    pub left: bool,
    pub first: bool,
    /// Say the indents even where the named style says the same: under a list style of the
    /// file, the indents of the list come over the named style's
    pub say: bool,
}

/// The highlight colours of Word, by name
fn highlight(name: &str) -> Option<String> {
    let hex = match name {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        "black" => "000000",
        "white" => "FFFFFF",
        h if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) => h,
        _ => return None,
    };
    Some(format!("#{}", hex.to_ascii_lowercase()))
}

/// The name in `fo:border` of the gaps of a pen of one line
pub(crate) fn line_kind(pen: BorderPen) -> &'static str {
    match pen.style_name() {
        "dotted" => "dotted",
        "dashed" => "dashed",
        "dotDash" => "dash-dot",
        "dotDotDash" => "dash-dot-dot",
        "dashSmallGap" | "dashDotStroked" => "fine-dashed",
        _ => "solid",
    }
}

/// The border of one side as `fo:border-*` says it
/// (`w_default` is the width the model has for the paragraph; the width of the pen is in eighths of
/// a point)
fn pen_border(pen: &BorderPen, w_default: f32) -> Option<String> {
    let name = *typeset::BORDER_STYLES.get(pen.style as usize)?;
    if matches!(name, "nil" | "none") {
        return Some("none".into());
    }
    let w = pen.sz.map(|s| s as f32 / 8.0).filter(|s| (s - w_default).abs() > 0.07).unwrap_or(w_default).max(0.05);
    let kind = match name {
        "double" | "thinThickSmallGap" | "thickThinSmallGap" => "double",
        _ => line_kind(*pen),
    };
    let c = match pen.color {
        PenColor::Rgb([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => "#000000".into(),
    };
    // (The width of `double` is that of the two lines and the gap between them)
    let w = if kind == "double" { w * 3.0 } else { w };
    Some(format!("{}pt {kind} {c}", trim(w, 2)))
}

/// A field written as an element around the text of its result
struct FieldSpan {
    from: usize,
    to: usize,
    open: String,
    close: String,
}

/// One atom of the text of a paragraph
#[derive(Clone, Copy, PartialEq)]
enum A {
    Ch(char),
    /// The mark of a note: the run that holds it
    Note,
}

#[derive(Clone, Copy)]
struct Atom {
    a: A,
    run: usize,
    off: usize,
}

/// Attributes of a properties element, in the order they are written
pub(crate) type Attrs = Vec<(String, String)>;

/// What a named paragraph style says in the terms of the paragraph writer: its attributes, and
/// its tab stops as written
pub(crate) struct ParaBase {
    pub attrs: Attrs,
    pub tabs: String,
    /// What the paragraph does not say it takes back from the style (an odt's paragraph holds
    /// the result of its styles, so a property it lacks is switched off). A composed docx
    /// paragraph that lacks a property inherits it: it is left to the style then
    pub reset: bool,
    /// The style is one the file defines and the paragraph holds only what it says over it: a
    /// property of the layered ones (`reader/layers.rs`) that it lacks is the style's, not
    /// switched off
    pub layered: bool,
    /// The attributes the style has now in the model (an edit changes them from the file's)
    pub current: Attrs,
}

/// What the styles say for the text of a run, for Western text and for East Asian text
pub(crate) struct RunBase {
    pub latin: Attrs,
    pub asian: Attrs,
}

/// What a paragraph property gets when the style over it says another thing and the paragraph
/// means the default: the key and the value that put it back. Properties that the model does not
/// hold, and the ones with no default that can be written, are left to the style
fn para_reset(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "fo:text-align" => ("fo:text-align", "start"),
        "fo:text-align-last" => ("fo:text-align-last", "start"),
        "fo:margin-left" => ("fo:margin-left", "0pt"),
        "fo:margin-right" => ("fo:margin-right", "0pt"),
        "fo:text-indent" => ("fo:text-indent", "0pt"),
        "fo:margin-top" => ("fo:margin-top", "0pt"),
        "fo:margin-bottom" => ("fo:margin-bottom", "0pt"),
        "style:contextual-spacing" => ("style:contextual-spacing", "false"),
        "fo:line-height" | "style:line-height-at-least" => ("fo:line-height", "100%"),
        "style:line-break" => ("style:line-break", "strict"),
        "style:punctuation-wrap" => ("style:punctuation-wrap", "hanging"),
        "style:text-autospace" => ("style:text-autospace", "ideograph-alpha"),
        "style:snap-to-layout-grid" => ("style:snap-to-layout-grid", "true"),
        "fo:word-wrap" => ("fo:word-wrap", "normal"),
        "style:writing-mode" => ("style:writing-mode", "page"),
        "fo:break-before" => ("fo:break-before", "auto"),
        "fo:keep-with-next" => ("fo:keep-with-next", "auto"),
        "fo:keep-together" => ("fo:keep-together", "auto"),
        "fo:background-color" => ("fo:background-color", "transparent"),
        "fo:border-top" => ("fo:border-top", "none"),
        "fo:border-bottom" => ("fo:border-bottom", "none"),
        "fo:border-left" => ("fo:border-left", "none"),
        "fo:border-right" => ("fo:border-right", "none"),
        "fo:padding" => ("fo:padding", "0pt"),
        _ => return None,
    })
}

/// [`para_reset`] without the properties a paragraph holds only when it says them itself
/// (the alignment, the space above and below, the line height and the indents)
fn para_reset_frozen(key: &str) -> Option<(&'static str, &'static str)> {
    match key {
        "fo:text-align" | "fo:margin-left" | "fo:margin-right" | "fo:text-indent" | "fo:margin-top" | "fo:margin-bottom" | "fo:line-height"
        | "style:line-height-at-least" | "style:line-break" | "style:punctuation-wrap" | "style:text-autospace" | "style:snap-to-layout-grid" => None,
        _ => para_reset(key),
    }
}

/// [`run_reset`] without the properties a run holds only when it says them itself (the weight, the
/// slant, the underline, the strike-through and the colour)
fn run_reset_frozen(key: &str) -> Option<(&'static str, &'static str)> {
    match key {
        "fo:font-weight" | "style:font-weight-asian" | "fo:font-style" | "style:font-style-asian" | "style:text-underline-style"
        | "style:text-line-through-style" | "fo:color" | "fo:language" | "fo:country" | "style:language-asian" | "style:country-asian" => None,
        _ => run_reset(key),
    }
}

/// The same for the properties of text
fn run_reset(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "fo:font-weight" => ("fo:font-weight", "normal"),
        "style:font-weight-asian" => ("style:font-weight-asian", "normal"),
        "fo:font-style" => ("fo:font-style", "normal"),
        "style:font-style-asian" => ("style:font-style-asian", "normal"),
        "style:text-underline-style" => ("style:text-underline-style", "none"),
        "style:text-line-through-style" => ("style:text-line-through-style", "none"),
        "fo:text-transform" => ("fo:text-transform", "none"),
        "style:script-type" => ("style:script-type", "auto"),
        "style:text-position" => ("style:text-position", "0% 100%"),
        "fo:color" => ("style:use-window-font-color", "true"),
        "fo:background-color" => ("fo:background-color", "transparent"),
        "fo:letter-spacing" => ("fo:letter-spacing", "normal"),
        "style:text-scale" => ("style:text-scale", "100%"),
        "fo:language" => ("fo:language", "en"),
        "fo:country" => ("fo:country", "US"),
        "style:language-asian" => ("style:language-asian", ASIAN_DEFAULT),
        "style:country-asian" => ("style:country-asian", ASIAN_DEFAULT),
        _ => return None,
    })
}

/// The properties that LibreOffice keeps in one item of its paragraph attributes: a paragraph
/// style that says one of them says the rest too, with 0 and "none" for what it leaves out (so
/// `style:contextual-spacing` alone in a paragraph style would take the space above and below away)
const PARA_GROUPS: &[&[&str]] = &[
    &["fo:margin-top", "fo:margin-bottom", "style:contextual-spacing"],
    &["fo:margin-left", "fo:margin-right", "fo:text-indent"],
    &["fo:border-top", "fo:border-bottom", "fo:border-left", "fo:border-right", "fo:padding"],
    &["fo:break-before", "fo:break-after"],
];
const RUN_GROUPS: &[&[&str]] = &[&["fo:language", "fo:country"], &["style:language-asian", "style:country-asian"]];

/// What `run_reset` gives East Asian language keys: filled in with the document's own default
const ASIAN_DEFAULT: &str = "\u{0}asian-default";

/// What `attrs` says over `base`: the attributes whose value is not the base's, and a reset for
/// each one of the base's that `attrs` does not have (`restate`: the base's own value, for the
/// others of a group that is said). Where one attribute of a group is said, the
/// others of the group are said with it (`attrs`' own, or else the reset of the base's)
fn over(attrs: Attrs, base: &[(String, String)], reset: fn(&str) -> Option<(&'static str, &'static str)>, groups: &[&[&str]], restate: Option<&[(String, String)]>) -> Attrs {
    // The attributes of the paragraph that are kept, by key; the resets that go after them
    let mut keep: Vec<bool> = attrs.iter().map(|(k, v)| base.iter().find(|(bk, _)| bk == k).is_none_or(|(_, bv)| bv != v)).collect();
    let mut resets: Attrs = Vec::new();
    for (bk, _) in base {
        if attrs.iter().any(|(k, _)| k == bk) {
            continue;
        }
        if let Some((rk, rv)) = reset(bk) {
            if !resets.iter().any(|(k, _)| k == rk) && !attrs.iter().any(|(k, _)| k == rk) {
                resets.push((rk.to_string(), rv.to_string()));
            }
        }
    }
    for g in groups {
        let said = |keep: &[bool], resets: &Attrs, k: &str| attrs.iter().zip(keep).any(|((a, _), kp)| *kp && a == k) || resets.iter().any(|(r, _)| r == k);
        if !g.iter().any(|k| said(&keep, &resets, k)) {
            continue;
        }
        for k in *g {
            if said(&keep, &resets, k) {
                continue;
            }
            if let Some(i) = attrs.iter().position(|(o, _)| o == k) {
                keep[i] = true;
            } else if let Some((_, bv)) = base.iter().find(|(o, _)| o == k) {
                if let Some((rk, rv)) = reset(k) {
                    resets.push((rk.to_string(), rv.to_string()));
                } else if let Some(now) = restate {
                    // (What the paragraph takes from the style is written out, as the style
                    // says it now, so that the others of the group that it says do not wipe it)
                    let v = now.iter().find(|(o, _)| o == k).map_or(bv.clone(), |(_, v)| v.clone());
                    resets.push((k.to_string(), v));
                }
            }
        }
    }
    let mut out: Attrs = attrs.into_iter().zip(keep).filter(|(_, kp)| *kp).map(|(a, _)| a).collect();
    out.extend(resets);
    out
}

/// The attributes of the borders of a paragraph and the room inside them
pub(crate) fn border_attrs(b: &typeset::ParaBorder) -> Attrs {
    let mut a: Attrs = Vec::new();
    if let Some(pens) = b.pens_to_write() {
        for (k, side) in ["top", "left", "bottom", "right"].iter().enumerate() {
            if let Some(v) = pens[k].as_ref().and_then(|pen| pen_border(pen, b.w_pt)) {
                a.push((format!("fo:border-{side}"), v));
            } else if b.present() {
                // (The four sides are one item of LibreOffice: one that is not said is none)
                a.push((format!("fo:border-{side}"), "none".into()));
            }
        }
    } else if b.present() {
        let line = format!("{}pt solid #000000", trim(b.w_pt.max(0.25), 2));
        for (on, side) in [(b.top, "top"), (b.left, "left"), (b.bottom, "bottom"), (b.right, "right")] {
            a.push((format!("fo:border-{side}"), if on { line.clone() } else { "none".into() }));
        }
    }
    if b.present() && b.space_pt > 0.0 {
        let sides = [(0, "top"), (1, "left"), (2, "bottom"), (3, "right")];
        let own = |i: usize| if b.side(i) { b.space_of(i) } else { 0.0 };
        if sides.iter().all(|(i, _)| !b.side(*i) || own(*i) == b.space_pt) {
            a.push(("fo:padding".to_string(), pt(b.space_pt)));
        } else {
            a.extend(sides.iter().map(|(i, side)| (format!("fo:padding-{side}"), pt(own(*i)))));
        }
    }
    a
}

/// The `style:tab-stops` element of a list of tab stops (nothing for an empty list)
pub(crate) fn tab_stops_xml(stops: &[typeset::TabStop]) -> String {
    let mut tabs = String::new();
    if !stops.is_empty() {
        tabs.push_str("<style:tab-stops>");
        for t in stops {
            let _ = write!(tabs, r#"<style:tab-stop style:position="{}""#, twips(t.twips));
            match t.kind {
                TabKind::Left => {}
                TabKind::Center => tabs.push_str(r#" style:type="center""#),
                TabKind::Right => tabs.push_str(r#" style:type="right""#),
                TabKind::Decimal => tabs.push_str(r#" style:type="char" style:char=".""#),
            }
            if let Some(c) = t.leader {
                let style = if c == '.' || c == '\u{00B7}' { "dotted" } else { "solid" };
                let _ = write!(tabs, r#" style:leader-style="{style}" style:leader-text="{}""#, esc(&c.to_string()));
            }
            tabs.push_str("/>");
        }
        tabs.push_str("</style:tab-stops>");
    }
    tabs
}

fn attrs_xml(a: &Attrs) -> String {
    let mut s = String::new();
    for (k, v) in a {
        let _ = write!(s, r#" {k}="{}""#, esc(v));
    }
    s
}

impl W<'_> {
    /// The attributes of the paragraph properties of a paragraph, and the tab stops and the
    /// drop cap that stand in the element. `named` says that the paragraph is written under a
    /// named style (a flag of contextual spacing is compared by it)
    pub(crate) fn para_attrs(&self, p: &Paragraph, skip: Skip, in_list: bool, named: bool) -> (Attrs, String, String) {
        let mut a: Attrs = Vec::new();
        let mut put = |k: &str, v: String| a.push((k.to_string(), v));
        // Alignment
        if p.align_explicit || p.align != typeset::Align::Left {
            put("fo:text-align", text_align(p.align).to_string());
            if p.align == typeset::Align::Distribute {
                put("fo:text-align-last", "justify".into());
            }
        }
        // Indents
        let left = if p.left_twips != 0 {
            p.left_twips
        } else if !in_list && p.indent > 0 {
            i32::from(p.indent) * 420
        } else {
            0
        };
        if !skip.left && (p.indent_explicit || left != 0) {
            put("fo:margin-left", twips(left));
        }
        if p.right_twips != 0 || (p.indent_explicit && self.doc.odf_source) {
            put("fo:margin-right", twips(p.right_twips));
        }
        if !skip.first && (p.indent_explicit || p.first_line_twips != 0) {
            put("fo:text-indent", twips(p.first_line_twips));
        }
        if p.before_explicit || p.space_before_pt != 0.0 {
            put("fo:margin-top", pt(p.space_before_pt));
        }
        if p.after_explicit || p.space_after_pt != 0.0 {
            put("fo:margin-bottom", pt(p.space_after_pt));
        }
        // Contextual spacing is compared by the named style the paragraph is written under
        if p.contextual_spacing == Some(true) && named {
            put("style:contextual-spacing", "true".into());
        }
        // Line height
        let line_pt = match p.line_pt {
            Some((v, _)) if p.line_drawn_pt == Some(v) => None,
            other => other,
        };
        match line_pt {
            Some((v, true)) => put("fo:line-height", pt(v)),
            Some((v, false)) => put("style:line-height-at-least", pt(v)),
            None => {
                if p.line_spacing > 0.0 && (p.line_spacing - 1.0).abs() > 0.001 {
                    put("fo:line-height", format!("{}%", (p.line_spacing * 100.0).round()));
                } else if p.line_explicit {
                    put("fo:line-height", "100%".into());
                }
            }
        }
        // East Asian line breaking
        match p.flags.kinsoku {
            Some(true) => put("style:line-break", "strict".into()),
            Some(false) => put("style:line-break", "normal".into()),
            None => {}
        }
        match p.flags.overflow_punct {
            Some(true) => put("style:punctuation-wrap", "hanging".into()),
            Some(false) => put("style:punctuation-wrap", "simple".into()),
            None => {}
        }
        match p.no_grid {
            Some(true) => put("style:snap-to-layout-grid", "false".into()),
            Some(false) => put("style:snap-to-layout-grid", "true".into()),
            None => {}
        }
        if p.auto_space_de == Some(false) && p.auto_space_dn == Some(false) {
            put("style:text-autospace", "none".into());
        } else if p.auto_space_de == Some(true) && p.auto_space_dn == Some(true) && self.doc.odf_source {
            put("style:text-autospace", "ideograph-alpha".into());
        }
        if p.flags.word_wrap == Some(false) {
            put("fo:word-wrap", "break-word".into());
        }
        if p.flags.bidi == Some(true) {
            put("style:writing-mode", "rl-tb".into());
        } else if let Some(d) = p.flags.text_dir {
            let wm = match d {
                TextDir::LrTb | TextDir::LrTbV => "lr-tb",
                TextDir::TbRl | TextDir::TbRlV => "tb-rl",
                TextDir::TbLrV => "tb-lr",
                TextDir::BtLr => "",
            };
            if !wm.is_empty() {
                put("style:writing-mode", wm.into());
            }
        }
        if p.page_break_before {
            put("fo:break-before", "page".into());
        }
        match p.keep_next {
            Some(true) => put("fo:keep-with-next", "always".into()),
            Some(false) => put("fo:keep-with-next", "auto".into()),
            None => {}
        }
        match p.keep_lines {
            Some(true) => put("fo:keep-together", "always".into()),
            Some(false) => put("fo:keep-together", "auto".into()),
            None => {}
        }
        match p.widow_control {
            Some(true) => {
                put("fo:orphans", "2".into());
                put("fo:widows", "2".into());
            }
            Some(false) => {
                put("fo:orphans", "0".into());
                put("fo:widows", "0".into());
            }
            None => {}
        }
        if let Some(c) = &p.shade {
            put("fo:background-color", hex(c));
        }
        // Borders
        for (k, v) in border_attrs(&p.border) {
            a.push((k, v));
        }
        let tabs = tab_stops_xml(&p.tab_stops);
        let drop = match (p.dropcap, p.dropcap_odf.as_ref()) {
            (_, Some(d)) => {
                let style = d.style.as_ref().map(|s| format!(r#" style:style-name="{}""#, crate::write::esc(&s.name))).unwrap_or_default();
                format!(r#"<style:drop-cap style:lines="{}" style:length="{}" style:distance="{}"{style}/>"#, d.lines, d.length, crate::write::mm(d.distance_mm))
            }
            (true, None) => r#"<style:drop-cap style:lines="3" style:length="1" style:distance="2mm"/>"#.to_string(),
            (false, None) => String::new(),
        };
        (a, tabs, drop)
    }

    /// What the named style `name` says in the terms of the paragraph writer; none when the
    /// styles of the output do not define it (the paragraph then says all of its properties)
    pub(crate) fn para_base(&mut self, name: &str) -> Option<Rc<ParaBase>> {
        if let Some(b) = self.para_bases.get(name) {
            return Some(b.clone());
        }
        let conv = self.conv.as_mut()?;
        let builtin = conv.st.style("paragraph", name)?.builtin;
        let virt = conv.style_para(name);
        if builtin {
            self.used_pool.insert(name.to_string());
        }
        let (attrs, tabs, _) = self.para_attrs(&virt, Skip::default(), false, true);
        let current = match self.doc.style_chain(name) {
            Some((_, pl)) => self.para_attrs(&self.docx_own_para(&pl), Skip::default(), false, true).0,
            None => Vec::new(),
        };
        let b = Rc::new(ParaBase { attrs, tabs, reset: true, layered: true, current });
        self.para_bases.insert(name.to_string(), b.clone());
        Some(b)
    }

    /// The properties of a paragraph as the content of its automatic style: what the paragraph
    /// says over the named style it stands on (`base`), or all of it
    pub(crate) fn para_props(&mut self, p: &Paragraph, skip: Skip, in_list: bool, base: Option<&ParaBase>) -> String {
        let named = base.is_some() || p.style_id.is_some();
        let (mut a, mut tabs, drop) = self.para_attrs(p, skip, in_list, named);
        let indents: Attrs = a.iter().filter(|(k, _)| skip.say && (k == "fo:margin-left" || k == "fo:text-indent")).cloned().collect();
        if let Some(b) = base {
            // (An indent the list level gives is neither the paragraph's to say nor the style's
            // to take back)
            // (The borders and the room inside them are the paragraph's to take back only where it
            // states them)
            let leave_border = b.layered && !p.border_explicit;
            let under: Attrs = b
                .attrs
                .iter()
                .filter(|(k, _)| !((skip.left && k == "fo:margin-left") || (skip.first && k == "fo:text-indent")))
                .filter(|(k, _)| !(leave_border && (k.starts_with("fo:border-") || k == "fo:padding")))
                .cloned()
                .collect();
            a = over(a, &under, if !b.reset { |_| None } else if b.layered { para_reset_frozen } else { para_reset }, PARA_GROUPS, b.layered.then_some(&b.current[..]));
            // The paragraphs of a list in the old mode (the mark at `text:space-before`) add
            // their own indents to the list's: the style's must not reach them
            for (skipped, key) in [(skip.left, "fo:margin-left"), (skip.first, "fo:text-indent")] {
                let zero = |v: &str| v.trim_end_matches("pt").parse::<f32>().is_ok_and(|x| x == 0.0);
                if in_list && skipped && p.list_gap_pt > 0.0 && b.attrs.iter().any(|(k, v)| k == key && !zero(v)) && !a.iter().any(|(k, _)| k == key) {
                    a.push((key.to_string(), "0pt".to_string()));
                }
            }
            if (b.layered && !p.tabs_explicit) || tabs == b.tabs {
                tabs.clear();
            } else if tabs.is_empty() {
                tabs = "<style:tab-stops/>".to_string();
            }
        }
        for (k, v) in indents {
            if !a.iter().any(|(x, _)| *x == k) {
                a.push((k, v));
            }
        }
        // An indent the file gave in characters is written so while it is what it was, and while a
        // character is as wide there: the size that the paragraph's own style gave its text is
        // written on the runs, so the named style has the word
        let first = |c: &typeset::IndChars| c.first_line.or(c.hanging.map(|v| -v));
        if let Some(c) = p.ind_chars.as_deref().filter(|c| self.doc.odf_source && c.at == [p.left_twips, p.right_twips, p.first_line_twips]) {
            let look = self.doc.style_chain(p.style_id.as_deref().unwrap_or("Standard")).map(|c| c.0).unwrap_or_default();
            let below = &self.doc.odf_default.0;
            let size = look.size_asian_pt.or(look.size_pt).or(below.size_asian_pt).or(below.size_pt).unwrap_or(self.doc.base_pt());
            for (((own, fo), v), now) in crate::styles::CHAR_INDENTS.into_iter().zip([c.left, c.right, first(c)]).zip(c.at) {
                let Some(v) = v.map(|v| v as f32 / 100.0).filter(|v| (v * size * 20.0 - now as f32).abs() < 1.0) else { continue };
                if let Some(at) = a.iter_mut().find(|(k, _)| k == fo) {
                    *at = (own.to_string(), format!("{v}ic"));
                }
            }
        }
        let inner = format!("{tabs}{drop}");
        if a.is_empty() && inner.is_empty() {
            return String::new();
        }
        let a = attrs_xml(&a);
        if inner.is_empty() {
            format!("<style:paragraph-properties{a}/>")
        } else {
            format!("<style:paragraph-properties{a}>{inner}</style:paragraph-properties>")
        }
    }

    /// The text properties a run says, as attributes. `defaults_out` leaves out what the
    /// document's default style says (a run that stands on no named style); the faces are
    /// families here, and become declarations when the attributes are written
    pub(crate) fn run_attrs(&self, r: &Run, latin: bool, asian: bool, defaults_out: bool) -> Attrs {
        let mut a: Attrs = Vec::new();
        let mut put = |k: &str, v: String| a.push((k.to_string(), v));
        let d = self.doc;
        if let Some(sz) = r.size_pt.filter(|sz| !defaults_out || d.size_pt != Some(*sz)) {
            if latin {
                put("fo:font-size", pt(sz));
            }
            if asian {
                put("style:font-size-asian", pt(sz));
            }
        }
        if let Some(f) = &r.font {
            if latin && (!defaults_out || d.font_latin.as_deref() != Some(f.as_str())) {
                put("style:font-name", f.clone());
            }
            if asian && !(defaults_out && d.font.as_deref() == Some(f.as_str()) && d.font != d.font_latin) {
                put("style:font-name-asian", f.clone());
            }
        }
        let f = &r.fmt;
        // The language of the text in the slot the run uses (the model has one for a run): both
        // slots in a run leave it to the styles. An odt's East Asian run is the only one that
        // carries the language of East Asian text
        // (A docx keeps `en-US` of a run, which overrides the default language of the file; the
        // odt written from it leaves American English to its styles, as it always did)
        // (A run of signs written for both scripts has the language of the script it was read in)
        // (A run with letters of both scripts says it for the script the language is of)
        let cjk = f.lang.as_deref().is_some_and(|l| ["ja", "zh", "ko"].contains(&l.split('-').next().unwrap_or("")));
        let west = if latin != asian { Some(latin) } else if typeset::font::east_asian_text(&r.text, false) { Some(!cjk) } else { Some(!f.explicit.asian) };
        if f.hint_ea {
            put("style:script-type", "asian".to_string());
        }
        if let Some((l, west)) = f.lang.as_deref().zip(west).filter(|(l, west)| (*west || d.odf_source) && (d.odf_source || *l != "en-US")) {
            let (lk, ck) = if west { ("fo:language", "fo:country") } else { ("style:language-asian", "style:country-asian") };
            match l.split_once('-') {
                Some((l, c)) => {
                    put(lk, l.to_string());
                    put(ck, c.to_string());
                }
                None => put(lk, l.to_string()),
            }
        }
        // A run of an odt that holds only what it says over its styles says an explicit off too
        let layered = d.odf_source && !f.explicit.whole;
        if f.bold || (layered && f.explicit.bold) {
            let v = if f.bold { "bold" } else { "normal" };
            if latin {
                put("fo:font-weight", v.into());
            }
            if asian {
                put("style:font-weight-asian", v.into());
            }
        }
        if f.italic || (layered && f.explicit.italic) {
            let v = if f.italic { "italic" } else { "normal" };
            if latin {
                put("fo:font-style", v.into());
            }
            if asian {
                put("style:font-style-asian", v.into());
            }
        }
        if f.underline {
            use typeset::deco::UlStyle as S;
            let d = f.deco().unwrap_or_default();
            let style = match d.style {
                S::Solid => "solid",
                S::Dotted => "dotted",
                S::Dash => "dash",
                S::LongDash => "long-dash",
                S::DotDash => "dot-dash",
                S::DotDotDash => "dot-dot-dash",
                S::Wave => "wave",
            };
            put("style:text-underline-style", style.into());
            if d.double {
                put("style:text-underline-type", "double".into());
            }
            put("style:text-underline-width", if d.heavy { "bold" } else { "auto" }.into());
            put("style:text-underline-color", d.color.map_or("font-color".into(), |c| format!("#{}", c.to_ascii_lowercase())));
            if !f.underlines(' ') {
                put("style:text-underline-mode", "skip-white-space".into());
            }
        } else if layered && f.explicit.underline {
            put("style:text-underline-style", "none".into());
        }
        if f.strike {
            put("style:text-line-through-style", "solid".into());
            put("style:text-line-through-type", "single".into());
        } else if layered && f.explicit.strike {
            put("style:text-line-through-style", "none".into());
        }
        if let Some(b) = f.border() {
            let colour = b.color.map_or("#000000".into(), |c| format!("#{}", c.to_ascii_lowercase()));
            put("loext:border", format!("{} solid {colour}", pt(b.w_pt)));
            put("loext:padding", pt(b.pad_pt));
        }
        if f.caps {
            put("fo:text-transform", "uppercase".into());
        }
        if f.superscript {
            put("style:text-position", "super 58%".into());
        } else if f.subscript {
            put("style:text-position", "sub 58%".into());
        }
        if let Some(c) = &f.color {
            put("fo:color", hex(c));
        } else if layered && f.explicit.color {
            // A run that turns off the colour of its styles
            put("style:use-window-font-color", "true".into());
        }
        if let Some(c) = f.highlight.as_deref().and_then(highlight) {
            put("fo:background-color", c);
        }
        if f.spacing_pt != 0.0 {
            put("fo:letter-spacing", pt(f.spacing_pt));
        }
        if f.w_pct > 0.0 && (f.w_pct - 100.0).abs() > 0.5 {
            put("style:text-scale", format!("{}%", trim(f.w_pct, 1)));
        }
        a
    }

    /// What a paragraph style and a character style say for the text of a run (none when the
    /// paragraph style is not one of the output's)
    fn run_base(&mut self, para: &str, chars: Option<&str>) -> Option<Rc<RunBase>> {
        let key = (para.to_string(), chars.map(str::to_string));
        if let Some(b) = self.run_bases.get(&key) {
            return Some(b.clone());
        }
        let b = if self.doc.odf_source {
            let conv = self.conv.as_ref()?;
            conv.st.style("paragraph", para)?;
            let (lat, asian_look) = (conv.style_run(para, chars, false), conv.style_run(para, chars, true));
            Rc::new(RunBase { latin: self.run_attrs(&lat, true, false, false), asian: self.run_attrs(&asian_look, false, true, false) })
        } else {
            // (`para` is the name in the odt; the docx styles are found by it)
            let id = self.docx_id_of(para)?;
            let cid = match chars {
                Some(c) => Some(self.docx_id_of(c)?),
                None => None,
            };
            self.docx_run_base(&id, cid.as_deref())
        };
        self.run_bases.insert(key, b.clone());
        Some(b)
    }

    /// The attributes of text properties in their final form: a face becomes the name of its
    /// declaration
    pub(crate) fn run_attrs_xml(&mut self, a: &Attrs) -> String {
        let mut s = String::new();
        for (k, v) in a {
            let v = match k.as_str() {
                "style:font-name" => self.font(v, false),
                "style:font-name-asian" => self.font(v, true),
                _ => v.clone(),
            };
            let _ = write!(s, r#" {k}="{}""#, esc(&v));
        }
        s
    }

    /// The attributes of the text properties of a run. A piece of text with
    /// East Asian letters takes the East Asian properties, one with the other
    /// letters the Western ones, and one with both takes both
    fn run_props(&mut self, r: &Run, chars: Option<&str>) -> String {
        // (Signs such as `…` or `→` are of the script of the text before them, which may change:
        // a run that begins with one takes both)
        let (mut latin, mut asian) = (false, false);
        for c in r.text.chars() {
            match typeset::font::odf_script(c) {
                Some(true) => asian = true,
                Some(false) => latin = true,
                None if c == ' ' || latin || asian => {}
                None => {
                    asian = true;
                    latin = true;
                }
            }
        }
        // (Spaces alone may be read in either script, and with the hint of East Asian script
        // the reader takes the East Asian properties for any sign: both are said)
        if (!latin && !asian) || r.fmt.hint_ea {
            latin = true;
            asian = true;
        }
        self.run_props_for(r, latin, asian, chars, true)
    }

    /// The text properties of a run for the Western letters, the East Asian ones, or both: what
    /// the run says over the styles it stands on (the paragraph's, and its character style `chars`)
    fn run_props_for(&mut self, r: &Run, latin: bool, asian: bool, chars: Option<&str>, over_styles: bool) -> String {
        let a = self.run_attrs_over(r, latin, asian, chars, over_styles);
        self.text_props_xml(&a)
    }

    fn text_props_xml(&mut self, a: &Attrs) -> String {
        let a = self.run_attrs_xml(a);
        if a.is_empty() {
            String::new()
        } else {
            format!("<style:text-properties{a}/>")
        }
    }

    /// The attributes of [`run_props_for`]
    fn run_attrs_over(&mut self, r: &Run, latin: bool, asian: bool, chars: Option<&str>, over_styles: bool) -> Attrs {
        if self.in_shape {
            let mut r = r.clone();
            r.size_pt = r.size_pt.or(self.doc.size_pt);
            r.font = r.font.or_else(|| self.doc.font.clone());
            return self.run_attrs(&r, latin, asian, false);
        }
        let base = if over_styles { self.cur_para.clone().and_then(|p| self.run_base(&p, chars)) } else { None };
        // (Over a named style what the document's default style says is not left out: the style
        // may say another thing. A mark written in full is over a style too)
        let mut a = self.run_attrs(r, latin, asian, self.cur_para.is_none());
        if let Some(b) = &base {
            let mut under: Attrs = Vec::new();
            if latin {
                under.extend(b.latin.iter().cloned());
            }
            if asian {
                under.extend(b.asian.iter().cloned());
            }
            let layered = self.doc.odf_source && !r.fmt.explicit.whole;
            a = over(a, &under, if layered { run_reset_frozen } else { run_reset }, RUN_GROUPS, None);
            // (the default East Asian language is the document's: `ja-JP` unless it says another)
            let asian_default = self.doc.lang_asian.clone().unwrap_or_else(|| "ja-JP".to_string());
            let (al, ac) = asian_default.split_once('-').map_or((asian_default.as_str(), None), |(l, c)| (l, Some(c)));
            for (k, v) in a.iter_mut().filter(|(_, v)| v == ASIAN_DEFAULT) {
                *v = if k == "style:language-asian" { al.to_string() } else { ac.unwrap_or("none").to_string() };
            }
        }
        a
    }

    /// The name of the style of a span for a run: its character style, with an automatic style
    /// on it for what the run says over that, or none when the run says nothing
    fn span_style(&mut self, r: &Run) -> Option<String> {
        let chars = self.char_style_of(r);
        let inner = self.run_props(r, chars.as_deref());
        match (inner.is_empty(), chars) {
            (true, c) => c,
            (false, c) => Some(self.auto_style("text", "T", c.as_deref(), "", &inner)),
        }
    }

    /// The character style a run names, when the output defines it
    fn char_style_of(&self, r: &Run) -> Option<String> {
        let id = r.fmt.style_id.as_deref().filter(|_| !self.in_shape)?;
        if self.doc.odf_source {
            self.conv.as_ref()?.st.style("text", id).map(|_| id.to_string())
        } else {
            self.docx_name(id, "character")
        }
    }

    /// The text properties of the paragraph mark, for a paragraph with no text. The model keeps
    /// the size and the font of the mark in the one empty run of such a paragraph (as a docx
    /// does), and LibreOffice takes the height of the empty line from them. They are written in
    /// full, not cut down to what differs from the paragraph's style: LibreOffice measures the line
    /// by the text properties of the paragraph itself (and of its marker style), and the style's
    /// do not give the same height (checked on 80a325a1: the empty paragraph before a table, and
    /// the headings in it)
    fn mark_props(&mut self, p: &Paragraph) -> Option<String> {
        let r = if p.runs.iter().any(|r| !r.text.is_empty() || r.fmt.footnote.is_some()) {
            // A paragraph with text: the mark it was read with, if the file has one
            p.mark.as_deref()?
        } else {
            p.runs.first()?
        };
        // A mark that says nothing over its paragraph's style has no marker: the style alone gives
        // the line its height, as it did in the file it was read from
        if self.doc.odf_source && !r.fmt.explicit.whole {
            let f = &r.fmt;
            let says = r.size_pt.is_some()
                || r.font.is_some()
                || f.explicit.is_any()
                || f.bold
                || f.italic
                || f.underline
                || f.strike
                || f.color.is_some()
                || f.lang.is_some();
            if !says {
                return None;
            }
        }
        let mut all = self.run_attrs_over(r, true, true, None, false);
        // The mark is written in full: what the styles under it say and the mark does not is
        // turned off (a mark that is not bold in a bold style)
        if self.doc.odf_source {
            if let Some(b) = self.cur_para.clone().and_then(|p| self.run_base(&p, None)) {
                for (k, _) in b.latin.iter().chain(&b.asian) {
                    if all.iter().any(|(a, _)| a == k) {
                        continue;
                    }
                    // (No face, over a style that has one: a declaration of no family)
                    if matches!(k.as_str(), "style:font-name" | "style:font-name-asian") && r.font.is_none() {
                        all.push((k.clone(), String::new()));
                        continue;
                    }
                    if let Some((rk, rv)) = run_reset(k).filter(|(rk, rv)| *rv != ASIAN_DEFAULT && !rk.contains("country") && !rk.contains("language")) {
                        if !all.iter().any(|(a, _)| a == rk) {
                            all.push((rk.to_string(), rv.to_string()));
                        }
                    }
                }
            }
        }
        // A mark that is measured in the East Asian face names the East Asian language that makes
        // it so (the reader gives the mark the language, `fmt.lang`), over the style's own
        if let Some(l) = r.fmt.lang.as_deref().filter(|l| ["ja", "zh", "ko"].contains(&l.split('-').next().unwrap_or(""))) {
            let (lk, ck) = ("style:language-asian", "style:country-asian");
            let (l, c) = l.split_once('-').map_or((l, None), |(l, c)| (l, Some(c)));
            if !all.iter().any(|(k, _)| k == lk) {
                all.push((lk.to_string(), l.to_string()));
                if let Some(c) = c {
                    all.push((ck.to_string(), c.to_string()));
                }
            }
        }
        let all = self.text_props_xml(&all);
        (!all.is_empty()).then_some(all)
    }

    /// A paragraph or a heading. `parent` is the named style of a body
    /// paragraph here (Standard in the text, Header in a header)
    pub(crate) fn para(&mut self, p: &Paragraph, parent: &str, skip: Skip, in_list: bool) -> String {
        if self.in_shape {
            return self.shape_para(p, skip, in_list);
        }
        let (tag, base) = match p.style {
            ParaStyle::Heading(n) => ("text:h", format!("Heading_20_{}", n.clamp(1, 9))),
            ParaStyle::Title => ("text:p", "Title".to_string()),
            ParaStyle::Quote => ("text:p", "Quotations".to_string()),
            ParaStyle::Toc(n) => ("text:p", format!("Contents_20_{}", n.clamp(1, 3))),
            ParaStyle::Tof => ("text:p", "Illustration_20_Index_20_1".to_string()),
            ParaStyle::Body => ("text:p", parent.to_string()),
        };
        // The named style the file gave the paragraph (a docx: the style of the model, under the
        // name LibreOffice gives it)
        // (The indent the list level gives does not reach a paragraph whose named style states
        // an indent itself: LibreOffice takes the style's. A docx style that states one is
        // written with it, so the paragraph says the indent of its own then)
        let mut skip = skip;
        let (base, pbase) = if self.doc.odf_source {
            let base = p.style_id.clone().unwrap_or(base);
            let pbase = self.para_base(&base);
            if pbase.is_none() {
                self.used_fixed.insert(base.clone());
            }
            (base, pbase)
        } else if let Some(s) = self.docx_para_style(p).cloned() {
            skip.left &= s.para.left_twips.is_none();
            skip.first &= s.para.first_line_twips.is_none();
            let name = super::styles::odt_names(&s).0;
            let b = match self.para_bases.get(&name) {
                Some(b) => b.clone(),
                None => {
                    let b = self.docx_para_base(&s.id);
                    self.para_bases.insert(name.clone(), b.clone());
                    b
                }
            };
            (name, Some(b))
        } else {
            (base, None)
        };
        let saved = std::mem::replace(&mut self.cur_para, pbase.as_ref().map(|_| base.clone()));
        let mut inner = self.para_props(p, skip, in_list, pbase.as_deref());
        // A paragraph that starts a section starts a page of the section's master page
        let mut attrs = String::new();
        if let Some((master, number)) = self.pending_master.take() {
            let _ = write!(attrs, r#" style:master-page-name="{}""#, esc(&master));
            if let Some(n) = number {
                let pn = format!(r#"<style:paragraph-properties style:page-number="{n}""#);
                inner = if inner.is_empty() { format!("{pn}/>") } else { inner.replacen("<style:paragraph-properties", &pn, 1) };
            }
            if inner.is_empty() {
                inner = "<style:paragraph-properties/>".to_string();
            }
        }
        // A heading that takes no number from the outline says so (`style:list-style-name=""`),
        // unless the style it stands on does
        if self.doc.odf_source && matches!(p.style, ParaStyle::Heading(_)) && !in_list && !p.outline_num {
            let numbered = self.conv.as_ref().is_some_and(|c| {
                let named = c.st.find("paragraph", &base, |s| s.list_style.clone());
                !c.st.outline.is_empty() && named.as_deref().is_none_or(|l| l == c.st.outline_name)
            });
            if numbered {
                attrs.push_str(r#" style:list-style-name="""#);
                if inner.is_empty() {
                    inner = "<style:paragraph-properties/>".to_string();
                }
            }
        }
        // A paragraph with no text takes the height of its line from the text properties of the
        // paragraph itself (the mark's, as the model keeps them): an empty line, or one with
        // nothing but a picture in it. The mark is written too, as LibreOffice does
        let mark = self.mark_props(p);
        // (For a paragraph with text the mark is the marker style alone: the text properties of
        // the paragraph would reach the runs that say nothing of their own)
        let has_text = p.runs.iter().any(|r| !r.text.is_empty() || r.fmt.footnote.is_some());
        if let (Some(m), false) = (&mark, has_text) {
            inner.push_str(m);
        }
        let style = if inner.is_empty() { base } else { self.auto_style("paragraph", "P", Some(&base), &attrs, &inner) };
        let mut x = format!(r#"<{tag} text:style-name="{}""#, esc(&style));
        if let Some(m) = mark.map(|m| self.auto_style("text", "T", None, "", &m)) {
            let _ = write!(x, r#" loext:marker-style-name="{}""#, esc(&m));
        }
        if let ParaStyle::Heading(n) = p.style {
            let _ = write!(x, r#" text:outline-level="{}""#, n.clamp(1, 9));
        }
        x.push('>');
        let (open, close) = self.change_wrap(p);
        x.push_str(&open);
        x.push_str(&self.inline(p));
        // The span of a paragraph with no text gives it its height
        if let (Some((face, pt)), false) = (&p.odf_empty_span, has_text) {
            let run = Run { text: "a".into(), size_pt: Some(*pt), font: face.clone(), fmt: Default::default() };
            let props = self.run_attrs_over(&run, true, false, None, false);
            let props = self.text_props_xml(&props);
            let style = self.auto_style("text", "T", None, "", &props);
            let _ = write!(x, r#"<text:span text:style-name="{}"/>"#, esc(&style));
        }
        x.push_str(&close);
        let _ = write!(x, "</{tag}>");
        self.cur_para = saved;
        x
    }

    /// A paragraph of the text of a shape: it stands on no named style and says all it has
    fn shape_para(&mut self, p: &Paragraph, skip: Skip, in_list: bool) -> String {
        let bare = Paragraph { style_id: None, style: ParaStyle::Body, ..p.clone() };
        let saved = self.cur_para.take();
        let mut inner = self.para_props(&bare, skip, in_list, None);
        if !bare.runs.iter().any(|r| !r.text.is_empty()) {
            if let Some(m) = self.mark_props(&bare) {
                inner.push_str(&m);
            }
        }
        if inner.is_empty() {
            inner = "<style:paragraph-properties/>".to_string();
        }
        let style = self.auto_style("paragraph", "P", None, "", &inner);
        let x = format!(r#"<text:p text:style-name="{}">{}</text:p>"#, esc(&style), self.inline(&bare));
        self.cur_para = saved;
        x
    }

    /// The content of a paragraph
    fn inline(&mut self, p: &Paragraph) -> String {
        // Atoms
        let mut atoms: Vec<Atom> = Vec::new();
        let mut off = 0usize;
        for (ri, r) in p.runs.iter().enumerate() {
            if r.fmt.footnote.is_some() {
                atoms.push(Atom { a: A::Note, run: ri, off });
            }
            for c in r.text.chars() {
                atoms.push(Atom { a: A::Ch(c), run: ri, off });
                off += c.len_utf8();
            }
        }
        let mut events = self.events(p);
        events.sort_by_key(|e| e.0);
        let fspans = self.field_spans(p, &atoms);
        // A mark of a change at the end keeps the space before it: the reader drops
        // the space at the end of a paragraph only when no change stands there
        let end_marked = self.tracked.suspend || events.iter().any(|e| e.0 >= off && e.1.starts_with("<text:change"));
        // Which spaces are written as they are
        let n = atoms.len();
        let mut literal = vec![false; n];
        let mut prev_other = false;
        let mut i = 0;
        while i < n {
            match atoms[i].a {
                A::Ch(' ') => {
                    let start = i;
                    while i < n && atoms[i].a == A::Ch(' ') {
                        i += 1;
                    }
                    if prev_other && (i < n || end_marked) {
                        literal[start] = true;
                    }
                    prev_other = false;
                }
                A::Ch('\t') | A::Ch('\n') => {
                    prev_other = false;
                    i += 1;
                }
                _ => {
                    prev_other = true;
                    i += 1;
                }
            }
        }
        let mut ei = 0usize;
        let mut out = String::new();
        let mut link: Option<(String, String)> = None;
        // The span being written: adjacent pieces with one style share it
        let mut cur: Option<(Option<String>, String)> = None;
        fn flush(out: &mut String, cur: &mut Option<(Option<String>, String)>) {
            if let Some((style, body)) = cur.take() {
                match style {
                    Some(s) => {
                        let _ = write!(out, r#"<text:span text:style-name="{}">{body}</text:span>"#, esc(&s));
                    }
                    None => out.push_str(&body),
                }
            }
        }
        let mut i = 0usize;
        while i < n {
            while ei < events.len() && events[ei].0 <= atoms[i].off {
                flush(&mut out, &mut cur);
                out.push_str(&events[ei].1);
                ei += 1;
            }
            let run = atoms[i].run;
            let mut j = i + 1;
            let fi = fspans.iter().position(|f| f.from <= atoms[i].off && atoms[i].off < f.to);
            if atoms[i].a != A::Note {
                while j < n
                    && atoms[j].run == run
                    && atoms[j].a != A::Note
                    && (ei >= events.len() || atoms[j].off < events[ei].0)
                    && fspans.iter().position(|f| f.from <= atoms[j].off && atoms[j].off < f.to) == fi
                {
                    j += 1;
                }
            }
            let r = &p.runs[run];
            let want = link_of(r);
            if want != link {
                flush(&mut out, &mut cur);
                if link.is_some() {
                    out.push_str("</text:a>");
                }
                if let Some((h, extra)) = &want {
                    let _ = write!(out, r#"<text:a xlink:type="simple" xlink:href="{}"{extra}>"#, esc(h));
                }
                link = want;
            }
            let body = if atoms[i].a == A::Note {
                r.fmt.footnote.clone().map(|f| self.note_xml(&f)).unwrap_or_default()
            } else {
                let piece = text_xml(&atoms[i..j], &literal[i..j]);
                match fi {
                    Some(k) => format!("{}{piece}{}", fspans[k].open, fspans[k].close),
                    None => self.field_wrap(r, piece, &atoms[i..j]),
                }
            };
            let style = self.span_style(r);
            match &mut cur {
                Some((s, b)) if *s == style && atoms[i].a != A::Note => b.push_str(&body),
                _ => {
                    flush(&mut out, &mut cur);
                    cur = Some((style, body));
                }
            }
            i = j;
        }
        flush(&mut out, &mut cur);
        if link.is_some() {
            out.push_str("</text:a>");
        }
        for e in &events[ei..] {
            out.push_str(&e.1);
        }
        out
    }

    /// The fields of a paragraph that are written as ODF fields: a date, a time
    /// (with a number style made from the picture) and an input field. One
    /// whose result is in more than one run, or that nothing can say in ODF,
    /// is left to its shown text
    fn field_spans(&mut self, p: &Paragraph, atoms: &[Atom]) -> Vec<FieldSpan> {
        let mut out = Vec::new();
        for sp in p.field_spans() {
            if sp.depth > 0 || !sp.has_result || sp.from >= sp.to {
                continue;
            }
            let runs: std::collections::BTreeSet<usize> = atoms.iter().filter(|a| a.off >= sp.from && a.off < sp.to).map(|a| a.run).collect();
            if runs.len() != 1 {
                continue;
            }
            let f = typeset::FieldInstr::parse(&sp.instr);
            let shown = p.text_between(sp.from, sp.to);
            match f.name.as_str() {
                "DATE" | "TIME" => {
                    let time = f.name == "TIME";
                    let Some(pic) = f.arg_of("@") else { continue };
                    if crate::datefmt::style_of("x", pic, time).is_none() {
                        continue;
                    }
                    let (key, pic2) = (format!("number|{time}|{pic}"), pic.to_string());
                    let style = self.raw_auto(key, "N", |name| crate::datefmt::style_of(name, &pic2, time).unwrap_or_default());
                    // A fixed date states its date; one that is not fixed states now
                    let now = typeset::FieldTime::now();
                    let stamp = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", now.year, now.month, now.day, now.hour, now.minute, now.second);
                    let value = if sp.locked {
                        if time {
                            let Some(t) = crate::datefmt::time_of(pic, &shown) else { continue };
                            format!("{:04}-{:02}-{:02}T{t}", now.year, now.month, now.day)
                        } else {
                            let Some(d) = crate::datefmt::iso_of(pic, &shown) else { continue };
                            format!("{d}T00:00:00")
                        }
                    } else {
                        stamp
                    };
                    let (tag, attr) = if time { ("text:time", "text:time-value") } else { ("text:date", "text:date-value") };
                    out.push(FieldSpan {
                        from: sp.from,
                        to: sp.to,
                        open: format!(r#"<{tag} style:data-style-name="{style}" {attr}="{value}" text:fixed="{}">"#, sp.locked),
                        close: format!("</{tag}>"),
                    });
                }
                "DOCVARIABLE" | "DOCPROPERTY" | "SET" => {
                    let Some((open, close)) = self.variable_tags(&f, Some(&shown)) else { continue };
                    out.push(FieldSpan { from: sp.from, to: sp.to, open, close });
                }
                "FILLIN" => {
                    let prompt = f.args.first().cloned().unwrap_or_default();
                    out.push(FieldSpan {
                        from: sp.from,
                        to: sp.to,
                        open: format!(r#"<text:text-input text:description="{}">"#, esc(&prompt)),
                        close: "</text:text-input>".into(),
                    });
                }
                _ => {}
            }
        }
        out
    }

    /// The element of a variable that is set (`SET`), a variable shown (`DOCVARIABLE`) or a user
    /// field shown (`DOCPROPERTY`), as the reader keeps them (see `Conv::variable`): the opening
    /// and the closing tag. `shown` is the text it shows; a setting that shows nothing is `None`
    fn variable_tags(&mut self, f: &typeset::FieldInstr, shown: Option<&str>) -> Option<(String, String)> {
        let name = f.args.first()?.clone();
        let kind = f.arg_of("t").unwrap_or("string").to_string();
        let style = match f.arg_of("@") {
            Some(pic) if matches!(kind.as_str(), "date" | "time") => {
                let time = kind == "time";
                crate::datefmt::style_of("x", pic, time)?;
                let (key, pic2) = (format!("number|{time}|{pic}"), pic.to_string());
                let st = self.raw_auto(key, "N", |n| crate::datefmt::style_of(n, &pic2, time).unwrap_or_default());
                format!(r#" style:data-style-name="{st}""#)
            }
            _ => String::new(),
        };
        let name = esc(&name);
        Some(match f.name.as_str() {
            "DOCVARIABLE" => (format!(r#"<text:variable-get text:name="{name}" office:value-type="{}"{style}>"#, esc(&kind)), "</text:variable-get>".into()),
            "DOCPROPERTY" => (format!(r#"<text:user-field-get text:name="{name}"{style}>"#), "</text:user-field-get>".into()),
            _ => {
                let value = f.args.get(1).cloned().unwrap_or_default();
                let display = f.arg_of("d").unwrap_or(if shown.is_some() { "value" } else { "none" });
                let formula = f.arg_of("f").map(|x| format!(r#" text:formula="{}""#, esc(x))).unwrap_or_default();
                (
                    format!(
                        r#"<text:variable-set text:name="{name}" office:value-type="{}" {}="{}"{formula} text:display="{}"{style}>"#,
                        esc(&kind),
                        super::value_attr(&kind),
                        esc(&value),
                        esc(display)
                    ),
                    "</text:variable-set>".into(),
                )
            }
        })
    }

    /// Ruby and cross references wrap the text of their run
    fn field_wrap(&mut self, r: &Run, piece: String, atoms: &[Atom]) -> String {
        if let Some(rb) = &r.fmt.ruby {
            let style = self.auto_style(
                "ruby",
                "Ru",
                None,
                "",
                r#"<style:ruby-properties style:ruby-position="above" style:ruby-align="center"/>"#,
            );
            return format!(
                r#"<text:ruby text:style-name="{}"><text:ruby-base>{piece}</text:ruby-base><text:ruby-text>{}</text:ruby-text></text:ruby>"#,
                esc(&style),
                esc(rb)
            );
        }
        if let Some(f) = &r.fmt.field {
            let shown: String = atoms.iter().filter_map(|a| if let A::Ch(c) = a.a { Some(c) } else { None }).collect();
            return format!(
                r#"<text:bookmark-ref text:reference-format="{}" text:ref-name="{}">{}</text:bookmark-ref>"#,
                if f.page { "page" } else { "text" },
                esc(&f.name),
                esc(&shown)
            );
        }
        if r.fmt.merge.is_some() {
            self.note("差し込みフィールド(odt に書けない。字だけが残る)");
        }
        if r.fmt.sdt.is_some() {
            self.note("記入欄(コンテンツコントロール。odt に書けない。字だけが残る)");
        }
        piece
    }

    /// A footnote or an endnote
    fn note_xml(&mut self, f: &FootnoteRef) -> String {
        let k = usize::from(f.endnote);
        self.note_count[k] += 1;
        let no = self.note_count[k];
        let fmt = if f.endnote { self.doc.endnote_fmt } else { self.doc.footnote_fmt };
        let class = if f.endnote { "endnote" } else { "footnote" };
        let id = self.note_ids[k].pop_front().unwrap_or_else(|| {
            let prefix = if f.endnote { "edn" } else { "ftn" };
            let mut n = no;
            while self.taken.contains(&format!("{prefix}{n}")) {
                n += 1;
            }
            let id = format!("{prefix}{n}");
            self.taken.insert(id.clone());
            id
        });
        let body = match self.footnote(&f.id, f.endnote) {
            Some(n) if !n.paragraphs.is_empty() => {
                let items = super::block::items_of_paras(&n.paragraphs);
                self.items(items, if f.endnote { "Endnote" } else { "Footnote" })
            }
            _ => String::from("<text:p/>"),
        };
        format!(
            r#"<text:note text:id="{id}" text:note-class="{class}"><text:note-citation>{}</text:note-citation><text:note-body>{body}</text:note-body></text:note>"#,
            esc(&fmt.label(no))
        )
    }
}

/// The link a run belongs to
/// The target of a link, and the attributes it carries: the tooltip (`w:tooltip`, ODF
/// `office:title`) and the frame it opens in (`w:tgtFrame`, `office:target-frame-name`). The
/// place in the target file (`w:docLocation`) follows the target after a `#`
fn link_of(r: &Run) -> Option<(String, String)> {
    let attrs = r.fmt.link_attrs.as_deref();
    let mut extra = String::new();
    if let Some(a) = attrs {
        if let Some(t) = a.tooltip.as_deref().filter(|t| !t.is_empty()) {
            let _ = write!(extra, r#" office:title="{}""#, esc(t));
        }
        if let Some(t) = a.tgt_frame.as_deref().filter(|t| !t.is_empty()) {
            let _ = write!(extra, r#" office:target-frame-name="{}""#, esc(t));
        }
    }
    if let Some(l) = &r.fmt.link {
        let target = match attrs.and_then(|a| a.doc_location.as_deref()).filter(|d| !d.is_empty() && !l.contains('#')) {
            Some(d) => format!("{l}#{d}"),
            None => l.clone(),
        };
        return Some((target, extra));
    }
    attrs.and_then(|a| a.anchor.as_ref()).map(|a| (format!("#{a}"), extra))
}

/// The text of some atoms with their tabs, line breaks and spaces
fn text_xml(atoms: &[Atom], literal: &[bool]) -> String {
    let mut s = String::new();
    let mut spaces = 0usize;
    let flush = |s: &mut String, spaces: &mut usize| {
        match *spaces {
            0 => {}
            1 => s.push_str("<text:s/>"),
            n => {
                let _ = write!(s, r#"<text:s text:c="{n}"/>"#);
            }
        }
        *spaces = 0;
    };
    for (k, a) in atoms.iter().enumerate() {
        let A::Ch(c) = a.a else { continue };
        if c == ' ' {
            if literal[k] {
                flush(&mut s, &mut spaces);
                s.push(' ');
            } else {
                spaces += 1;
            }
            continue;
        }
        flush(&mut s, &mut spaces);
        match c {
            '\t' => s.push_str("<text:tab/>"),
            '\n' => s.push_str("<text:line-break/>"),
            c if c == PAGE_MARK => s.push_str(r#"<text:page-number text:select-page="current">1</text:page-number>"#),
            c if c == PAGES_MARK => s.push_str("<text:page-count>1</text:page-count>"),
            '\r' => {}
            c => s.push_str(&esc(&c.to_string())),
        }
    }
    flush(&mut s, &mut spaces);
    s
}

impl W<'_> {
    /// The marks in the line of a paragraph and the byte of the text they
    /// stand at: pictures, bookmarks, the ends of tracked changes
    pub(crate) fn events(&mut self, p: &Paragraph) -> Vec<(usize, String)> {
        let mut ev = Vec::new();
        for img in &p.images {
            if img.off != usize::MAX && img.shape.is_none() {
                if let Some(x) = self.inline_image(img) {
                    ev.push((img.off, x));
                }
            }
        }
        // Pictures put in by this program (loaded from a file named in an .md or .adoc, inserted
        // on the screen) stand in the line the same way; one that has no bytes is left out
        for img in &p.images_new {
            if !img.bytes.is_empty() && img.tex.is_none() && img.shape.is_none() {
                if let Some(x) = self.inline_image(img) {
                    ev.push((img.off.min(usize::MAX - 1), x));
                }
            }
        }
        if !p.anchors.is_empty() || p.images.iter().any(|i| i.off == usize::MAX || i.shape.is_some()) {
            let anchored = self.anchored(p);
            ev.extend(anchored);
        }
        ev.extend(self.change_events(p));
        ev.extend(self.bookmark_events(p));
        // A variable that is set and shows nothing stands where it is set
        for sp in p.field_spans() {
            if sp.depth == 0 && (!sp.has_result || sp.from >= sp.to) {
                let f = typeset::FieldInstr::parse(&sp.instr);
                if f.name == "SET" {
                    if let Some((open, _)) = self.variable_tags(&f, None) {
                        ev.push((sp.from, format!("{}</text:variable-set>", open)));
                    }
                }
            }
        }
        // The comments of the paragraph stand at its start
        for c in &p.comments {
            self.next_comment += 1;
            let mut x = format!(r#"<office:annotation office:name="__Annotation__{}">"#, self.next_comment);
            if !c.author.is_empty() {
                let _ = write!(x, "<dc:creator>{}</dc:creator>", esc(&c.author));
            }
            if let Some(d) = c.date.as_deref().filter(|d| !d.is_empty()) {
                // The stored value is a local wall clock; LibreOffice reads a
                // value with no zone as local time, so a trailing Z is dropped
                let _ = write!(x, "<dc:date>{}</dc:date>", esc(d.strip_suffix('Z').unwrap_or(d)));
            }
            if let Some(n) = c.initials.as_deref().filter(|n| !n.is_empty()) {
                let _ = write!(x, "<meta:creator-initials>{}</meta:creator-initials>", esc(n));
            }
            for line in c.text.split('\n') {
                let _ = write!(x, "<text:p>{}</text:p>", esc(line));
            }
            x.push_str("</office:annotation>");
            ev.push((0, x));
        }
        ev
    }

    /// The marks of the bookmarks. A bookmark that starts and ends in one place
    /// is a `text:bookmark`; one that has only one of its marks is not written
    fn bookmark_events(&mut self, p: &Paragraph) -> Vec<(usize, String)> {
        let len = p.text_len();
        let marks: Vec<&typeset::BookmarkMark> = p.bookmarks.iter().filter(|m| m.is_bookmark() && self.bookmarks.contains_key(&m.id)).collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < marks.len() {
            let m = marks[i];
            let name = esc(&self.bookmarks[&m.id]);
            let at = m.off.min(len);
            if m.start {
                if let Some(e) = marks.get(i + 1).filter(|e| !e.start && e.id == m.id && e.off == m.off) {
                    let _ = e;
                    out.push((at, format!(r#"<text:bookmark text:name="{name}"/>"#)));
                    i += 2;
                    continue;
                }
                out.push((at, format!(r#"<text:bookmark-start text:name="{name}"/>"#)));
            } else {
                out.push((at, format!(r#"<text:bookmark-end text:name="{name}"/>"#)));
            }
            i += 1;
        }
        out
    }
}

#[allow(dead_code)]
fn _list_kind(_: ListKind) {}

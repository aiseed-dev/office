//! **Markdown** (docs/design/flet-client.ja.adoc, "段 5 の状態 その 3"; step 5
//! of the Flet client).
//!
//! The Dart client draws it with the `flutter_markdown` package and its default
//! style sheet built from the Material 3 text theme (`MarkdownStyleSheet.fromTheme`),
//! with a few colours of its own that were measured on the real client:
//!
//! * a paragraph is 14 / 20 (bodyMedium); the headings are 24 / 32, 22 / 28,
//!   16 / 24 medium, and three of 16 / 24 (headlineSmall, titleLarge, titleMedium,
//!   bodyLarge);
//! * blocks are 8 apart, and so are the items of a list, and a list item's own blocks;
//! * a list item has a marker 28 wide (the bullet is centred in 24, a number is
//!   at the right of them) and nested lists indent by that much;
//! * a quote has a 3 wide bar in primary on the left and a fill of
//!   surface-container-highest, 8 at the sides and 4 above and below, and is as wide
//!   as its text (with a `md_style_sheet` it is the plain flutter_markdown one: light blue, 8 all round, no bar); a code block is the same fill, 8 all round, full width, with the
//!   text in the monospace font at 14 / 20; a rule is 5 high in outline;
//! * links are blue (`Colors.blue`), emphasis is italic, strong is bold, a deletion
//!   has a line through it; inline code is in the monospace font;
//! * a table has equal columns, cells with 16 at the sides and 8 above and below,
//!   1px lines in outline, and a medium-weight header that is centred unless the
//!   column says otherwise.
//!
//! The syntax comes from `typeset::md` and the extension set (`extension_set`).
//! A tap on a link sends `tap_link` with the address; the address is not opened.
//!
//! Read: `value`, `extension_set`, `soft_line_break`, `on_tap_link`, and from
//! `md_style_sheet` the text styles of the paragraph, the headings, the link,
//! emphasis, strong, deletion and inline code (`size`, `weight`, `color`, `italic`),
//! `block_spacing` and `list_indent`. Not read: `selectable`, `code_theme` (a code
//! block has no colours), `code_style_sheet`, `fit_content`, `shrink_wrap`,
//! `latex_*`, `image_error_content`, `auto_follow_links` and the other fields of
//! the style sheet. An image is drawn as its alt text.

use typeset::md::{self, Align, Block, Ext, Inline};
use super::*;
use fletview::Prop;
use std::rc::Rc;

/// `Colors.blue`, the colour of a link
const LINK: u32 = 0x2196F3;

/// Flutter's `Icons.check_box` and `check_box_outline_blank`
const CHECK_BOX: i64 = 66862;
const CHECK_BOX_BLANK: i64 = 66863;

/// The parsed blocks of each Markdown control, with the text and the set they were parsed from
pub(super) type Cache = std::cell::RefCell<HashMap<ControlId, (String, String, Rc<Vec<Block>>)>>;

/// How a run of text is drawn
#[derive(Clone, Copy)]
struct Style {
    size: f32,
    line: f32,
    weight: FontWeight,
    italic: bool,
    color: gpui::Rgba,
}

/// The things that change how blocks are drawn
#[derive(Clone, Copy)]
struct Sheet<'a> {
    c: &'a Control,
    spacing: f32,
    indent: f32,
    soft: bool,
    /// Inside a quote, whose text has the style `blockquote_text_style`, not the paragraph's
    quote: bool,
}

/// The first installed monospace face (Flutter asks for `monospace`, which fontconfig
/// resolves; on this machine to Noto Sans Mono CJK JP)
fn mono_family() -> Option<String> {
    static FAMILY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FAMILY
        .get_or_init(|| {
            ["Noto Sans Mono CJK JP", "Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono", "Menlo", "Consolas", "Courier New"]
                .iter()
                .find_map(|n| typeset::font::resolve(n).map(|f| f.ascii.clone()))
        })
        .clone()
}

/// The font of a run: the page's, or the monospace one, in a weight and a slant
fn run_font(weight: FontWeight, italic: bool, mono: bool) -> gpui::Font {
    let mut f = page_font_cached().unwrap_or_else(|| gpui::font(".SystemUIFont"));
    if mono {
        if let Some(m) = mono_family() {
            f.family = m.into();
        }
    }
    f.weight = weight;
    f.style = if italic { gpui::FontStyle::Italic } else { gpui::FontStyle::Normal };
    f
}

/// Whether a block takes the whole width: a code block, a rule or a table, or a
/// quote or a list that holds one
fn is_full(b: &Block) -> bool {
    match b {
        Block::Code { .. } | Block::Rule | Block::Table { .. } => true,
        Block::Quote(v) => v.iter().any(is_full),
        Block::List { items, .. } => items.iter().any(|i| i.blocks.iter().any(is_full)),
        _ => false,
    }
}

/// One piece of a text with its own look
struct Piece {
    text: String,
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    /// The index in the list of links
    link: Option<usize>,
    /// An image's alt text, drawn dimmed
    dim: bool,
}

impl FletView {
    /// Whether a Markdown takes all the width it is offered: one with a code
    /// block, a rule or a table has a child that does
    pub(super) fn markdown_wants_full(&self, c: &Control) -> bool {
        self.markdown_blocks(c).iter().any(is_full)
    }

    /// The blocks of the text, parsed again only when the text or the set changed
    fn markdown_blocks(&self, c: &Control) -> Rc<Vec<Block>> {
        let value = c.get_str("value").unwrap_or("").to_string();
        let set = c.get_str("extension_set").unwrap_or("none").to_string();
        let mut cache = self.md_cache.borrow_mut();
        if let Some((v, s, b)) = cache.get(&c.id) {
            if *v == value && *s == set {
                return b.clone();
            }
        }
        let blocks = Rc::new(md::parse(&value, Ext::of(&set)));
        cache.insert(c.id, (value, set, blocks.clone()));
        blocks
    }

    /// A text style of the style sheet (`md_style_sheet.<name>`): size, weight,
    /// colour, italic
    fn md_style(&self, c: &Control, name: &str, base: Style) -> Style {
        let k = self.scheme();
        let Some(p) = c.get("md_style_sheet").and_then(|s| s.get(name)) else { return base };
        let size = boxes::num(p, "size").map(|v| v as f32);
        Style {
            size: size.unwrap_or(base.size),
            // A size of its own keeps the multiplier of the theme (the line is 1.43 of it for the body)
            line: size.map_or(base.line, |s| s * base.line / base.size),
            weight: boxes::text(p, "weight").map(weight).unwrap_or(base.weight),
            italic: p.get("italic").and_then(Prop::as_value).and_then(Value::as_bool).unwrap_or(base.italic),
            color: boxes::text(p, "color").and_then(|s| color(s, k)).unwrap_or(base.color),
        }
    }

    pub(super) fn markdown(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let blocks = self.markdown_blocks(c);
        let sheet = Sheet {
            c,
            spacing: c.get("md_style_sheet").and_then(|s| boxes::num(s, "block_spacing")).map_or(8.0, |v| v as f32),
            indent: c.get("md_style_sheet").and_then(|s| boxes::num(s, "list_indent")).map_or(24.0, |v| v as f32),
            soft: c.get_bool("soft_line_break") == Some(true),
            quote: false,
        };
        let mut d = div().flex().flex_col().items_start();
        if self.markdown_wants_full(c) {
            d = d.w_full();
        }
        d.child(self.md_column(&blocks, &sheet, cx)).into_any_element()
    }

    /// Blocks one under another, `block_spacing` apart
    fn md_column(&self, blocks: &[Block], sheet: &Sheet, cx: &mut Context<Self>) -> AnyElement {
        let items: Vec<AnyElement> = blocks.iter().map(|b| self.md_block(b, sheet, cx)).collect();
        let mut d = div().flex().flex_col().items_start().gap(px(sheet.spacing)).max_w_full();
        if blocks.iter().any(is_full) {
            d = d.w_full();
        }
        d.children(items).into_any_element()
    }

    fn md_block(&self, b: &Block, sheet: &Sheet, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let c = sheet.c;
        let on_surface = gpui::rgb(k.on_surface);
        let body = Style { size: 14.0, line: 20.0, weight: FontWeight::NORMAL, italic: false, color: on_surface };
        match b {
            Block::Para(v) => self.md_text(v, self.md_style(c, if sheet.quote { "blockquote_text_style" } else { "p_text_style" }, body), sheet, cx),
            Block::Heading(level, v) => {
                let base = match level {
                    1 => Style { size: 24.0, line: 32.0, ..body },
                    2 => Style { size: 22.0, line: 28.0, ..body },
                    3 => Style { size: 16.0, line: 24.0, weight: FontWeight::MEDIUM, ..body },
                    _ => Style { size: 16.0, line: 24.0, ..body },
                };
                self.md_text(v, self.md_style(c, &format!("h{level}_text_style"), base), sheet, cx)
            }
            // The Flet sets never turn HTML blocks on; the text is shown if one is made anyway
            Block::Html(t) => self.md_text(&[Inline::Text(t.clone())], self.md_style(c, "p_text_style", body), sheet, cx),
            Block::Rule => div().w_full().h(px(5.0)).bg(gpui::rgb(k.outline)).into_any_element(),
            Block::Code { text, .. } => {
                let family = mono_family();
                let mut t = div().text_size(px(14.0)).line_height(px(20.0)).text_color(on_surface).max_w_full();
                if let Some(f) = family {
                    t = t.font_family(f);
                }
                div().w_full().p(px(8.0)).rounded(px(2.0)).bg(gpui::rgb(k.surface_container_highest)).child(t.child(SharedString::from(text.clone()))).into_any_element()
            }
            Block::Quote(v) => {
                let primary = gpui::rgb(k.primary);
                let inner = Sheet { quote: true, ..*sheet };
                let mut q = div().relative().flex().flex_col().max_w_full().rounded(px(2.0));
                if v.iter().any(is_full) {
                    q = q.w_full();
                }
                if c.get("md_style_sheet").is_some() {
                    // With a style sheet of its own the real client keeps flutter_markdown's quote:
                    // `Colors.blue.shade100`, 8 all round, and no bar
                    q.p(px(8.0)).bg(gpui::rgb(0xBBDEFB)).child(self.md_column(v, &inner, cx)).into_any_element()
                } else {
                    q.pl(px(11.0))
                        .pr(px(8.0))
                        .py(px(4.0))
                        .bg(gpui::rgb(k.surface_container_highest))
                        .child(div().absolute().top_0().left_0().h_full().w(px(3.0)).rounded_tl(px(2.0)).rounded_bl(px(2.0)).bg(primary))
                        // Flutter draws a faint line along the right edge too (a border that has a width on one side only)
                        .child(div().absolute().top(px(2.0)).right_0().bottom(px(2.0)).w(px(1.0)).bg(alpha(primary, 0.245)))
                        .child(self.md_column(v, &inner, cx))
                        .into_any_element()
                }
            }
            Block::List { ordered, start, items } => {
                let rows: Vec<AnyElement> = items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let marker = match (item.task, ordered) {
                            (Some(done), _) => {
                                let ink = gpui::rgb(k.primary);
                                let ch = fletview::icon_char(if done { CHECK_BOX } else { CHECK_BOX_BLANK }).unwrap_or(' ');
                                div()
                                    .relative()
                                    .top(px(-2.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(self.md_style(c, "p_text_style", body).line))
                                    .child(
                                        div()
                                            .size(px(14.0))
                                            .font_family(fletview::MATERIAL_ICONS_FAMILY)
                                            .text_size(px(14.0))
                                            .line_height(px(14.0))
                                            .font_weight(FontWeight::NORMAL)
                                            .text_color(ink)
                                            .child(SharedString::from(ch.to_string())),
                                    )
                                    .into_any_element()
                            }
                            (None, true) => div().w_full().text_right().child(SharedString::from(format!("{}.", *start as usize + i))).into_any_element(),
                            (None, false) => div().w_full().text_center().child("•").into_any_element(),
                        };
                        let mut r = div().flex().flex_row().items_start().max_w_full();
                        if item.blocks.iter().any(is_full) {
                            r = r.w_full();
                        }
                        r.child(
                                div()
                                    .flex_shrink_0()
                                    .w(px(sheet.indent + 4.0))
                                    .pr(px(4.0))
                                    .text_size(px(14.0))
                                    // The marker sits on the baseline of the item's first line, which has the
                                    // paragraph's size: centre it in a line of that height
                                    .line_height(px(self.md_style(c, "p_text_style", body).line))
                                    .text_color(on_surface)
                                    .child(div().flex().justify_center().w_full().child(marker)),
                            )
                            .child(div().flex_1().min_w_0().child(self.md_column(&item.blocks, sheet, cx)))
                            .into_any_element()
                    })
                    .collect();
                let mut l = div().flex().flex_col().items_start().gap(px(sheet.spacing)).max_w_full();
                if is_full(b) {
                    l = l.w_full();
                }
                l.children(rows).into_any_element()
            }
            Block::Table { aligns, head, rows } => self.md_table(aligns, head, rows, sheet, cx),
        }
    }

    /// A table: equal columns, lines in outline (the outer ones inside the table's edge,
    /// the inner ones centred on the edge between two cells)
    fn md_table(&self, aligns: &[Align], head: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>], sheet: &Sheet, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let line = gpui::rgb(k.outline);
        let body = Style { size: 14.0, line: 20.0, weight: FontWeight::NORMAL, italic: false, color: gpui::rgb(k.on_surface) };
        let n = aligns.len();
        let mut all: Vec<AnyElement> = Vec::new();
        let total = rows.len() + 1;
        for r in 0..total {
            let (cells, header) = if r == 0 { (head, true) } else { (rows[r - 1].as_slice(), false) };
            let row_cells: Vec<AnyElement> = (0..n)
                .map(|ci| {
                    let al = aligns[ci];
                    let style = if header { Style { weight: FontWeight::SEMIBOLD, ..body } } else { body };
                    let text = self.md_text(cells.get(ci).map_or(&[][..], |v| v.as_slice()), style, sheet, cx);
                    // The header is centred unless the column says otherwise
                    let justify = |d: gpui::Div| match (al, header) {
                        (Align::Right, _) => d.items_end(),
                        (Align::Center, _) | (Align::None, true) => d.items_center(),
                        _ => d.items_start(),
                    };
                    let mut cell = div().relative().flex_1().min_w_0().flex().flex_col().justify_center().px(px(16.0)).py(px(8.0));
                    cell = justify(cell).child(text);
                    // The line under the row and the one at its left, half on each side of the edge
                    if r + 1 < total {
                        cell = cell.child(div().absolute().left_0().bottom_0().w_full().h(px(1.0)).bg(alpha(line, 0.5)));
                    }
                    if r > 0 {
                        cell = cell.child(div().absolute().left_0().top_0().w_full().h(px(1.0)).bg(alpha(line, 0.5)));
                    }
                    if ci + 1 < n {
                        cell = cell.child(div().absolute().right(px(-0.5)).top_0().h_full().w(px(1.0)).bg(line));
                    }
                    cell.into_any_element()
                })
                .collect();
            all.push(div().flex().flex_row().items_stretch().w_full().children(row_cells).into_any_element());
        }
        div()
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .children(all)
            .child(div().absolute().top_0().left_0().size_full().border_1().border_color(line))
            .into_any_element()
    }

    /// Inline content as one wrapped text: runs for the looks, and the links clickable.
    /// Inline code is drawn smaller than the text (Flutter: 0.85 of bodyMedium), which one
    /// text cannot hold in gpui, so a text with code in it is laid out word by word.
    fn md_text(&self, inlines: &[Inline], style: Style, sheet: &Sheet, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let c = sheet.c;
        let mut pieces: Vec<Piece> = Vec::new();
        let mut urls: Vec<String> = Vec::new();
        fn walk(v: &[Inline], at: (bool, bool, bool, Option<usize>), soft: bool, out: &mut Vec<Piece>, urls: &mut Vec<String>) {
            let (bold, italic, strike, link) = at;
            let piece = |text: String, code: bool, dim: bool| Piece { text, bold, italic, strike, code, link, dim };
            for x in v {
                match x {
                    Inline::Text(t) => out.push(piece(t.clone(), false, false)),
                    Inline::Code(t) => out.push(piece(t.clone(), true, false)),
                    Inline::FootnoteRef(l) => out.push(piece(format!("[^{l}]"), false, false)),
                    Inline::Soft => out.push(piece(if soft { "\n".into() } else { " ".into() }, false, false)),
                    Inline::Break => out.push(piece("\n".into(), false, false)),
                    Inline::Image { alt, .. } => out.push(piece(alt.clone(), false, true)),
                    Inline::Emph(c) => walk(c, (bold, true, strike, link), soft, out, urls),
                    Inline::Strong(c) => walk(c, (true, italic, strike, link), soft, out, urls),
                    Inline::Strike(c) => walk(c, (bold, italic, true, link), soft, out, urls),
                    Inline::Link { text, url } => {
                        urls.push(url.clone());
                        let at = urls.len() - 1;
                        walk(text, (bold, italic, strike, Some(at)), soft, out, urls)
                    }
                }
            }
        }
        walk(inlines, (false, false, false, None), sheet.soft, &mut pieces, &mut urls);
        let a_style = self.md_style(c, "a_text_style", Style { color: gpui::rgb(LINK), ..style });
        let em_style = self.md_style(c, "em_text_style", Style { italic: true, ..style });
        let strong_style = self.md_style(c, "strong_text_style", Style { weight: FontWeight::BOLD, ..style });
        let del_style = self.md_style(c, "del_text_style", style);
        // bodyMedium at 0.85 of its size, in the monospace face
        let code_style = self.md_style(c, "code_text_style", Style { size: 14.0 * 0.85, line: 14.0 * 0.85 * 20.0 / 14.0, ..style });
        let dim = gpui::rgb(k.on_surface_variant);
        let look = |p: &Piece| -> Look {
            let mut l = Look { weight: style.weight, italic: style.italic, ink: style.color, size: style.size, strike: p.strike };
            if p.italic {
                l.italic = em_style.italic;
                l.ink = em_style.color;
            }
            if p.bold {
                l.weight = strong_style.weight;
                l.ink = strong_style.color;
            }
            if p.code {
                l.ink = code_style.color;
                l.weight = code_style.weight;
                l.italic = code_style.italic;
                l.size = code_style.size;
            }
            if p.link.is_some() {
                l.ink = a_style.color;
            }
            if p.strike {
                l.ink = del_style.color;
            }
            if p.dim {
                l.ink = dim;
            }
            l
        };
        let runs_of = |text: &str, l: &Look, mono: bool| -> Vec<gpui::TextRun> {
            let strike = l.strike.then(|| gpui::StrikethroughStyle { thickness: px(1.0), color: Some(l.ink.into()) });
            let split = if mono || l.weight.0 < FontWeight::SEMIBOLD.0 { None } else { font_runs(text, l.weight, l.italic, l.ink.into()) };
            match split {
                Some(mut v) => {
                    for r in &mut v {
                        r.strikethrough = strike.clone();
                    }
                    v
                }
                None => vec![gpui::TextRun { len: text.len(), font: run_font(l.weight, l.italic, mono), color: l.ink.into(), background_color: None, underline: None, strikethrough: strike }],
            }
        };
        let id = c.id;
        let view = cx.entity();
        let link_text = |styled: gpui::StyledText, text: &SharedString, ranges: Vec<std::ops::Range<usize>>, urls_of: Vec<String>| -> AnyElement {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(text.as_ref(), &mut h);
            let uid: gpui::ElementId = (name("mdt", id), std::hash::Hasher::finish(&h) as usize).into();
            let view = view.clone();
            gpui::InteractiveText::new(uid, styled)
                .on_click(ranges, move |ix, _window, app| {
                    let url = urls_of[ix].clone();
                    view.update(app, |this, cx| this.markdown_link(id, url, cx));
                })
                .into_any_element()
        };

        if pieces.iter().any(|p| p.code) {
            // Word by word: every word is a text of its own, so that the code can have its own size.
            // The spaces that start a piece belong to the word before it (a line does not start with a space).
            struct Atom {
                text: String,
                look: Look,
                mono: bool,
                link: Option<usize>,
                /// Spaces drawn after the text, in the look of the surrounding text
                trail: String,
            }
            let mut atoms: Vec<Atom> = Vec::new();
            for p in &pieces {
                let l = look(p);
                let tokens: Vec<String> = if p.code { vec![p.text.clone()] } else { words(&p.text) };
                for mut t in tokens {
                    if !p.code && t.chars().all(|c| c == ' ') && t != "\n" {
                        if let Some(prev) = atoms.last_mut().filter(|a| a.text != "\n") {
                            prev.trail.push_str(&t);
                            continue;
                        }
                    }
                    if !p.code && t.starts_with(' ') && t != "\n" {
                        let spaces = t.len() - t.trim_start_matches(' ').len();
                        if let Some(prev) = atoms.last_mut().filter(|a| a.text != "\n") {
                            prev.trail.push_str(&t[..spaces]);
                            t = t[spaces..].to_string();
                        }
                    }
                    atoms.push(Atom { text: t, look: Look { ..l }, mono: p.code, link: p.link, trail: String::new() });
                }
            }
            let mut row = div().flex().flex_row().flex_wrap().items_baseline().max_w_full().text_size(px(style.size)).line_height(px(style.line)).text_color(style.color);
            for a in &atoms {
                if a.text == "\n" {
                    // A line break: an empty item as wide as the row
                    row = row.child(div().w_full().h(px(0.0)));
                    continue;
                }
                let line = if a.mono { code_style.line } else { style.line };
                // The spaces after the word are part of the same text, in the look of the surrounding text
                let text = SharedString::from(format!("{}{}", a.text, a.trail));
                let mut runs = runs_of(&a.text, &a.look, a.mono);
                if a.mono {
                    for r in &mut runs {
                        r.background_color = Some(gpui::Hsla::from(gpui::rgb(k.surface)));
                    }
                }
                if !a.trail.is_empty() {
                    let plain = Look { weight: style.weight, italic: style.italic, ink: style.color, size: style.size, strike: false };
                    runs.extend(runs_of(&a.trail, &plain, false));
                }
                let styled = gpui::StyledText::new(text.clone()).with_runs(runs);
                let inner = match a.link {
                    Some(li) => link_text(styled, &text, vec![0..a.text.len()], vec![urls[li].clone()]),
                    None => styled.into_any_element(),
                };
                // gpui's baseline of a smaller text sits lower than Flutter's: 2 for text of the body's size
                let up = if a.mono && style.size <= 16.0 { -2.0 } else { 0.0 };
                row = row.child(div().relative().top(px(up)).flex_shrink_0().text_size(px(a.look.size)).line_height(px(line)).child(inner));
            }
            return row.into_any_element();
        }

        let mut text = String::new();
        let mut runs: Vec<gpui::TextRun> = Vec::new();
        let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
        let mut range_of_link: Vec<Option<usize>> = vec![None; urls.len()];
        for p in &pieces {
            if p.text.is_empty() {
                continue;
            }
            let l = look(p);
            let start = text.len();
            text.push_str(&p.text);
            runs.extend(runs_of(&p.text, &l, false));
            if let Some(li) = p.link {
                match range_of_link[li] {
                    // The pieces of one link are next to each other
                    Some(r) => ranges[r].end = text.len(),
                    None => {
                        range_of_link[li] = Some(ranges.len());
                        ranges.push(start..text.len());
                    }
                }
            }
        }
        let mut d = div().text_size(px(style.size)).line_height(px(style.line)).text_color(style.color).max_w_full();
        if text.is_empty() {
            return d.h(px(style.line)).into_any_element();
        }
        let text = SharedString::from(text);
        let styled = gpui::StyledText::new(text.clone()).with_runs(runs);
        if ranges.is_empty() {
            d = d.child(styled);
        } else {
            let urls_of: Vec<String> = range_of_link.iter().enumerate().filter_map(|(l, r)| r.map(|_| urls[l].clone())).collect();
            d = d.child(link_text(styled, &text, ranges, urls_of));
        }
        d.into_any_element()
    }

    /// A tap on a link: `tap_link` with the address (it is not opened here)
    fn markdown_link(&mut self, id: ControlId, url: String, cx: &mut Context<Self>) {
        self.event(id, "tap_link", Value::str(&url));
        cx.notify();
    }
}

/// How one piece of text is drawn
#[derive(Clone, Copy)]
struct Look {
    weight: FontWeight,
    italic: bool,
    ink: gpui::Rgba,
    size: f32,
    strike: bool,
}

/// A text cut into the pieces a line may break between: a word with the spaces after it,
/// and every character of Japanese or Chinese (which has no spaces) with the spaces after it;
/// a newline is a piece of its own
fn words(s: &str) -> Vec<String> {
    let wide = |c: char| (c as u32) >= 0x2E80;
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_spaces = false;
    for c in s.chars() {
        if c == '\n' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push("\n".into());
            in_spaces = false;
            continue;
        }
        let space = c == ' ';
        // A word ends after its spaces, and a wide character ends the word before it and after it
        if !cur.is_empty() && ((in_spaces && !space) || wide(c) || cur.chars().last().is_some_and(wide)) {
            out.push(std::mem::take(&mut cur));
        }
        in_spaces = space;
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

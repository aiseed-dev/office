//! The document with the looks of its styles and of the template put into its paragraphs, for the
//! screen and the paper. The document itself keeps what it states

use super::*;
use crate::doc::{Paragraph, StyleInfo, StyleLook, StyleParaLook, TableStyleLook};
use std::collections::{BTreeMap, BTreeSet};

pub fn compose(doc: &Document, theme: &Theme) -> Document {
    let mut out = doc.clone();
    compose_page(&mut out, theme);
    // The title of a table is drawn as a paragraph above it. It goes at the end of the blocks
    // while the styles are put on, so that it gets the look of a block title like any paragraph,
    // and moves into its table when that is done (the blocks keep their numbers)
    let n_blocks = out.blocks.len();
    let titled = titles_as_blocks(&mut out);
    // An odt's paragraphs hold what they say themselves over their styles: the styles go under them
    // first, and what follows sees whole paragraphs, as it always did
    if doc.odf_source {
        OdfLayers::new(doc).apply_all(&mut out);
    }
    let styles = DocStyles::of(&out, doc);
    // The indents of a docx are measured in twips once its styles are known
    let in_twips = !doc.styles.is_empty() && !doc.odf_source;
    if in_twips {
        each_paragraph(&mut out, &mut |p| {
            if p.list == crate::ListKind::None && p.indent > 0 && p.left_twips == 0 {
                steps_in_twips(p);
                p.state_indent(&[0]);
            }
        });
    }
    // Paragraphs of one style next to each other (`w:contextualSpacing`; a list is closed up by
    // it): the styles the paragraphs name are read before the looks go on
    let close_ids: Vec<Option<String>> = out
        .blocks
        .iter()
        .map(|b| match b {
            Block::Para(p) => run_on_style(p, doc.odf_source),
            _ => None,
        })
        .collect();
    styles.put_on_tables(&mut out, doc);
    let mut close = vec![false; close_ids.len()];
    for (i, block) in out.blocks.iter_mut().enumerate() {
        if let Block::Para(para) = block {
            close[i] = styles.put_on_paragraph(para, i == 0, doc, theme);
        }
    }
    let cuts = breaks_of_runs_on(&close_ids, &close, doc.odf_source);
    for (block, (before, after)) in out.blocks.iter_mut().zip(cuts) {
        let Block::Para(para) = block else { continue };
        if before {
            para.space_before_pt = 0.0;
        }
        if after {
            para.space_after_pt = 0.0;
        }
    }
    put_on_runs(&mut out, theme);
    if theme.setting.per_section() {
        sections_on_new_pages(&mut out);
    }
    if let Some(color) = &doc.color {
        default_color(&mut out, color);
    }
    if in_twips {
        each_paragraph(&mut out, &mut steps_in_twips);
    }
    if let Some(kern) = out.kern {
        default_kerning(&mut out, kern);
    }
    let made = out.blocks.split_off(n_blocks);
    for (i, b) in titled.into_iter().zip(made) {
        if let (Block::Table(t), Block::Para(p)) = (&mut out.blocks[i], b) {
            t.title_para = Some(Box::new(p));
        }
    }
    out
}

/// Every paragraph of the body and of its tables
fn each_paragraph(out: &mut Document, f: &mut impl FnMut(&mut Paragraph)) {
    for b in &mut out.blocks {
        match b {
            Block::Para(p) => f(p),
            Block::Table(t) => t.for_each_paragraph_mut(f),
        }
    }
}

/// Puts the titles of the tables at the end of the blocks. The answer is where the tables are
fn titles_as_blocks(out: &mut Document) -> Vec<usize> {
    let title = |b: &Block| match b {
        Block::Table(t) if t.float_y_mm.is_none() => t.title.clone().filter(|s| !s.trim().is_empty()),
        _ => None,
    };
    let titled: Vec<(usize, String)> = out.blocks.iter().enumerate().filter_map(|(i, b)| Some((i, title(b)?))).collect();
    out.blocks.extend(titled.iter().map(|(_, s)| Block::Para(Paragraph::for_table_title(s))));
    titled.into_iter().map(|(i, _)| i).collect()
}

/// The looks of the styles that the document brings with it. They count before the template: a
/// docx has its `styles.xml`, and its headings keep the size, colour and alignment stated there
struct DocStyles {
    /// The styles that paragraphs and runs name (`w:pStyle`, and `w:rStyle`, ECMA-376 17.3.2.29)
    own: Vec<(String, StyleLook, StyleParaLook)>,
    /// The default paragraph style (`w:style w:default="1"`), which a paragraph follows that
    /// names none
    default_para: Option<(StyleLook, StyleParaLook)>,
    tables: BTreeMap<String, TableStyleLook>,
    /// The default table style, for a table that names none. It holds the `w:tblCellMar` that a
    /// table starts from (ECMA-376 17.7.6, 17.4.42)
    default_table: Option<TableStyleLook>,
}

impl DocStyles {
    fn of(out: &Document, doc: &Document) -> DocStyles {
        let all = || out.styles.iter().chain(out.styles_new.iter());
        let default_of = |kind: &str| all().find(|s| s.default && s.kind == kind);
        let look = |id: &str| {
            let (l, mut p) = out.style_bundle(id)?;
            ind_default_under(&mut p, &doc.ind_default);
            Some((l, p))
        };
        // The paragraphs of an odt already hold what their styles gave them (the reader works
        // the chain out), and the styles it carries (`StyleInfo::odf`) have no look of their own
        let names = if doc.odf_source { BTreeSet::new() } else { named_styles(out) };
        let own = names.into_iter().filter_map(|id| look(&id).map(|(l, p)| (id, l, p))).collect();
        let kinds: Vec<&StyleInfo> = all().filter(|s| s.kind == "table").collect();
        let tables = kinds
            .iter()
            .filter(|s| !s.table.is_empty())
            .map(|s| (s.id.clone(), whole_table_style(&kinds, &s.id)))
            .collect();
        DocStyles {
            own,
            default_para: default_of("paragraph").and_then(|s| look(&s.id)),
            tables,
            default_table: default_of("table").map(|s| s.table.clone()),
        }
    }

    /// The table styles and the paragraphs in the cells. The layers of docx, the strongest first:
    /// what the paragraph states, its style, the `w:pPr` of the table style, the document's
    /// defaults
    fn put_on_tables(&self, out: &mut Document, doc: &Document) {
        for block in &mut out.blocks {
            let Block::Table(t) = block else { continue };
            let named = t.style.as_deref().and_then(|id| self.tables.get(id));
            apply_table_style(
                t,
                named.or(self.default_table.as_ref()),
                &self.own,
                self.default_para.as_ref(),
                doc.space_after_pt,
                doc.line_spacing,
                doc.align,
                doc.auto_space_pt(),
                doc.odf_source,
                &self.tables,
            );
        }
    }

    /// The looks for a paragraph of the body: its style in the document, the document's defaults
    /// (`w:docDefaults`), and the template for a style that the document does not define. Answers
    /// whether the paragraph has contextual spacing
    fn put_on_paragraph(&self, para: &mut Paragraph, first: bool, doc: &Document, theme: &Theme) -> bool {
        let named = para.style_id.as_deref().and_then(|id| self.own.iter().find(|(i, _, _)| i == id));
        let look = match (named, &self.default_para) {
            (Some((_, l, p)), _) => Some((l, p)),
            (None, Some((l, p))) if para.style_id.is_none() => Some((l, p)),
            _ => None,
        };
        if let Some((l, p)) = look {
            apply_own_style(para, l, p, &self.own);
        }
        default_align(para, look.is_some_and(|(_, p)| p.align.is_some()), doc.align);
        let of_style = named.and_then(|(_, _, p)| p.contextual_spacing);
        let close = para.contextual_spacing.or(of_style) == Some(true);
        document_defaults(para, doc.space_after_pt, doc.line_spacing);
        auto_spacing(para, first, false, doc.auto_space_pt());
        // A paragraph of an odt on a style that the file defines looks as that style says: a
        // heading that is not bold there stays so (the template made it bold)
        let defined = || doc.odf_source && run_on_style(para, true).is_some_and(|id| doc.defines_para_style(&id));
        if named.is_none() && !defined() {
            put_on_template(para, theme);
        }
        close
    }
}

/// Every style that a paragraph or a run names, in the body and inside tables
fn named_styles(out: &Document) -> BTreeSet<String> {
    let paragraphs = out.blocks.iter().flat_map(|b| match b {
        Block::Para(p) => vec![p],
        Block::Table(t) => t.all_paragraphs(),
    });
    let mut names = BTreeSet::new();
    for p in paragraphs {
        names.extend(p.style_id.clone());
        names.extend(p.runs.iter().filter_map(|r| r.fmt.style_id.clone()));
    }
    names
}

/// A table style with what it takes from the style it is based on (`w:basedOn`, ECMA-376 17.7.6)
fn whole_table_style(kinds: &[&StyleInfo], id: &str) -> TableStyleLook {
    let mut now = id;
    let mut whole = TableStyleLook::default();
    for _ in 0..16 {
        let Some(s) = kinds.iter().find(|s| s.id == now) else { break };
        whole.inherit(&s.table);
        match s.based_on.as_deref() {
            Some(o) => now = o,
            None => break,
        }
    }
    whole
}

/// The template's look for a paragraph. A style that the paragraph names counts before the fixed
/// name of its role: what the user made is used by its name
fn put_on_template(para: &mut Paragraph, theme: &Theme) {
    let named = para.style_id.as_deref().and_then(|id| theme.style(id));
    let Some(def) = named.or_else(|| Theme::role_name(para.style).and_then(|n| theme.style(n))) else { return };
    if let Some(a) = def.align {
        para.align = a;
    }
    if para.shade.is_none() {
        para.shade = def.shade.clone();
    }
    if para.space_before_pt == 0.0 && !para.before_explicit {
        para.space_before_pt = def.space_before_pt;
    }
    if para.space_after_pt == 0.0 && !para.after_explicit {
        para.space_after_pt = def.space_after_pt;
    }
    if let Some(ls) = def.line_spacing.filter(|_| para.line_spacing <= 0.0) {
        para.line_spacing = ls;
    }
    // The indent of the first line is a number of full-width characters of the paragraph's size.
    // What the paragraph states (docx) counts first
    if let Some(chars) = def.first_line_chars.filter(|_| para.first_line_twips == 0) {
        let pt = def.size_pt.or(theme.size_pt).unwrap_or(crate::DEFAULT_PT);
        para.first_line_twips = (chars * pt * 20.0).round() as i32;
    }
    for r in &mut para.runs {
        if r.size_pt.is_none() {
            r.size_pt = def.size_pt;
        }
        if r.font.is_none() {
            r.font = def.font.clone();
        }
        r.fmt.bold |= def.bold;
        r.fmt.italic |= def.italic;
        r.fmt.underline |= def.underline;
        if r.fmt.color.is_none() && !r.fmt.explicit.color {
            r.fmt.color = def.color.clone();
        }
    }
}

/// The template's styles that runs name. They go on after those of the paragraphs, because a name
/// on the characters is nearer to them. What only a paragraph can have (shade, alignment, spaces)
/// does nothing here
fn put_on_runs(out: &mut Document, theme: &Theme) {
    for block in &mut out.blocks {
        let Block::Para(para) = block else { continue };
        for r in &mut para.runs {
            let Some(def) = r.fmt.style_id.as_deref().and_then(|name| theme.style(name)) else { continue };
            if def.size_pt.is_some() {
                r.size_pt = def.size_pt;
            }
            if def.font.is_some() {
                r.font = def.font.clone();
            }
            r.fmt.bold |= def.bold;
            r.fmt.italic |= def.italic;
            r.fmt.underline |= def.underline;
            if def.color.is_some() {
                r.fmt.color = def.color.clone();
            }
        }
    }
}

/// One section on each page (slides): a page break before every heading 1, as
/// `w:pageBreakBefore`. The layout breaks the pages, so the lines after it start at the top
fn sections_on_new_pages(out: &mut Document) {
    for block in &mut out.blocks {
        let Block::Para(para) = block else { continue };
        if para.style == crate::doc::ParaStyle::Heading(1) {
            para.page_break_before = true;
        }
    }
}

/// The document's own text colour (`w:docDefaults`, ECMA-376 17.3.2.6) reaches a run that neither
/// states a colour nor gets one from a style. A run that states `auto`, itself or through its
/// style, keeps it
fn default_color(out: &mut Document, color: &str) {
    each_paragraph(out, &mut |p| {
        for r in &mut p.runs {
            if r.fmt.color.is_none() && !r.fmt.explicit.color {
                r.fmt.color = Some(color.to_string());
            }
        }
    });
}

/// The font kerning of the document's defaults (`w:docDefaults`, ECMA-376 17.3.2.19) reaches every
/// run that no style and no run gave one
fn default_kerning(out: &mut Document, kern: f32) {
    each_paragraph(out, &mut |p| {
        for r in &mut p.runs {
            r.fmt.kern.get_or_insert(kern);
        }
    });
}

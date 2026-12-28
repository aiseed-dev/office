//! The styles of the workbook that is written: the formats, the fonts of the phonetic guides and
//! the looks of the conditional formats

use super::*;

pub(super) struct StylesOut {
    /// The formats of the original file, by their number (`None`: there is no original)
    pub orig_fmts: Option<Vec<book::CellFormat>>,
    /// The number of each format that is written
    pub style_idx: std::collections::BTreeMap<book::CellFormat, usize>,
    /// Whether the style numbers of the original are still right
    pub styles_kept: bool,
    pub guide_font_ids: std::collections::HashMap<String, u32>,
    orig_dxf_looks: Vec<book::CondLook>,
    /// The new `dxf`s; their ids start at `dxf_off`
    pub dxf_list: Vec<book::CondLook>,
    pub dxf_off: usize,
    /// `xl/styles.xml`
    pub xml: String,
}

/// The number of the original format while a cell, a row or a column still has the format it was
/// read with
fn same_as_read(orig: &Option<Vec<book::CellFormat>>, xf: Option<&u32>, fmt: &book::CellFormat) -> Option<u32> {
    let i = *xf?;
    (orig.as_ref()?.get(i as usize)? == fmt).then_some(i)
}

/// The `dxf` of the original that a look was read from, while the look is still the same
fn own_dxf(orig: &[book::CondLook], l: &book::CondLook) -> Option<usize> {
    l.src_dxf.filter(|&i| orig.get(i).is_some_and(|d| *d == l.dxf_part()))
}

impl StylesOut {
    pub fn line_kept(&self, xf: Option<&u32>, fmt: &book::CellFormat) -> Option<u32> {
        same_as_read(&self.orig_fmts, xf, fmt)
    }

    pub fn reuse_dxf(&self, l: &book::CondLook) -> Option<usize> {
        own_dxf(&self.orig_dxf_looks, l)
    }

    pub fn make(book: &Book, orig_styles: Option<&str>) -> StylesOut {
        // 原本の書式表を読み戻す(据え置き合成の照合用)。
        // 読みと同じ関数で解くので、読みで拾えない書式も**同じように**落ち、
        // 「触っていないセル」は必ず一致して原本の索引のまま書き戻る
        let orig_fmts: Option<Vec<book::CellFormat>> =
            orig_styles.as_ref().map(|xml| crate::xlsx::styles::parse(xml, &book.theme));
        // 使われている書式を集めて表にする(据え置きのセルは除く)。
        // 索引を <c s="…"> に配る
        // (format 0 needs no number: the plain one, or that of the sheets)
        let base = book.sheets.iter().find_map(|s| s.base_fmt.as_ref());
        let is_base = |f: &book::CellFormat| base.map_or_else(|| f.is_plain(), |b| b == f);
        let used: Vec<book::CellFormat> = {
            let mut v = Vec::new();
            for sh in &book.sheets {
                for (c, f) in &sh.col_fmt {
                    if same_as_read(&orig_fmts, sh.col_xf.get(c), f).is_none() && !is_base(f) && !v.contains(f) {
                        v.push(f.clone());
                    }
                }
                for (r, f) in &sh.row_fmt {
                    if same_as_read(&orig_fmts, sh.row_xf.get(r), f).is_none() && !is_base(f) && !v.contains(f) {
                        v.push(f.clone());
                    }
                }
            }
            for sh in &book.sheets {
                for (p, c) in &sh.cells {
                    if same_as_read(&orig_fmts, sh.style_of.get(p), &c.fmt).is_some() {
                        continue;
                    }
                    if !is_base(&c.fmt) && !v.contains(&c.fmt) {
                        v.push(c.fmt.clone());
                    }
                }
            }
            v
        };
        // A cell given a built-in style (Heading 1, Accent1, ...) points to it, so the style is
        // written even when the book never listed it (ECMA-376 18.8.7, 18.8.8)
        let named_new: Vec<(String, book::CellFormat)> = {
            let mut v = book.named_styles_new.clone();
            for f in &used {
                let Some(n) = f.style.as_deref() else { continue };
                let known = book.named_styles.iter().any(|(m, _, _)| m == n) || v.iter().any(|(m, _)| m == n);
                if !known {
                    if let Some(b) = book::cellstyle::by_name(n) {
                        let mut sf = b.fmt.clone();
                        sf.style = None;
                        v.push((n.to_string(), sf));
                    }
                }
            }
            v
        };
        // Whether the styles of the original file stay as they are (new ones are added after
        // them): the style numbers of the original are still right then
        let mut styles_kept = true;
        let (mut styles_xml, style_idx) = match orig_styles
            .as_ref()
            .and_then(|xml| crate::xlsx::styles::append_to(xml, &used, &named_new, &book.named_styles))
        {
            Some(r) => r,
            // 原本が無い(新規)か、節の見つからない styles.xml なら作り直し
            None => {
                styles_kept = false;
                crate::xlsx::styles::build(&used, &named_new, Some(&default_font_of(book)), base)
            }
        };
        // The fonts of the phonetic guides: a font the file had keeps its number, a new one is added
        // to `<fonts>`
        let guide_font_ids: std::collections::HashMap<String, u32> = {
            let orig: Vec<Option<book::GuideFont>> = orig_styles
                .map(|x| crate::xlsx::styles::guide_fonts(x, &book.theme))
                .unwrap_or_default();
            let mut ids = std::collections::HashMap::new();
            let mut fresh: Vec<book::GuideFont> = Vec::new();
            for sh in &book.sheets {
                for l in sh.phonetic_look.values() {
                    let Some(f) = &l.font else { continue };
                    if styles_kept && l.font_id.is_some_and(|i| orig.get(i as usize).and_then(|o| o.as_ref()) == Some(f)) {
                        continue;
                    }
                    if !fresh.contains(f) {
                        fresh.push(f.clone());
                    }
                }
            }
            if let Some(first) = crate::xlsx::styles::append_guide_fonts(&mut styles_xml, &fresh) {
                for (k, f) in fresh.iter().enumerate() {
                    ids.insert(format!("{f:?}"), (first + k) as u32);
                }
            }
            ids
        };
        // 条件付き書式の見た目(dxfs)。全シートの規則から集めて番号を振る
        // The `dxf`s of the original file. A rule whose look is still the one it was read with
        // points at its own `dxf` again, so that what the model does not hold (borders, number
        // formats) stays
        let orig_dxf_looks: Vec<book::CondLook> =
            orig_styles.map(|x| crate::xlsx::read::parse_dxfs(x, &book.theme)).unwrap_or_default();
        let dxf_list: Vec<book::CondLook> = {
            let mut v: Vec<book::CondLook> = Vec::new();
            for sh in &book.sheets {
                // A rule of the extension holds its look itself
                for r in sh.cond.iter().filter(|r| !x14_cond::is_x14(r)) {
                    // The options of a bar or an icon set are not part of a dxf
                    if own_dxf(&orig_dxf_looks, &r.look).is_none() && !v.contains(&r.look.dxf_part()) {
                        v.push(r.look.dxf_part());
                    }
                }
                for f in sh.filter.iter().chain(sh.table_filters.values()) {
                    for c in &f.cols {
                        if let Some(l) = color_filter_look(&c.crit) {
                            if !v.contains(&l) {
                                v.push(l);
                            }
                        }
                    }
                }
            }
            v
        };
        // The `dxf`s the original styles.xml already has stay as they are: table styles
        // (`tableStyleElement/@dxfId`), tables and pivot tables point at them. The ones made here
        // come after them, so their ids start at `dxf_off`.
        let (orig_dxfs_inner, dxf_off) = original_dxfs(&styles_xml);
        let styles_xml = if dxf_list.is_empty() {
            styles_xml
        } else {
            let mut dx = format!("<dxfs count=\"{}\">{orig_dxfs_inner}", dxf_off + dxf_list.len());
            for look in &dxf_list {
                dx.push_str(&format!("<dxf>{}</dxf>", dxf_inner(look, &book.theme)));
            }
            dx.push_str("</dxfs>");
            let mut s = styles_xml;
            // 原本に dxfs の節があれば置き換える(二重の節は不正)。無ければ挿す
            if let Some(i) = s.find("<dxfs") {
                let end = match s[i..].find("</dxfs>") {
                    Some(j) => i + j + "</dxfs>".len(),
                    // <dxfs count="0"/> の自己完結形
                    None => i + s[i..].find("/>").map(|j| j + 2).unwrap_or(0),
                };
                if end > i {
                    s.replace_range(i..end, &dx);
                }
            } else if let Some(p) = s.rfind("</styleSheet>") {
                s.insert_str(p, &dx);
            }
            s
        };
        StylesOut { orig_fmts, style_idx, styles_kept, guide_font_ids, orig_dxf_looks, dxf_list, dxf_off, xml: styles_xml }
    }
}

/// The children of a `dxf` that gives a cell this look
pub(super) fn dxf_inner(look: &book::CondLook, theme: &[String]) -> String {
    let mut out = String::new();
    // A colour that was a theme colour in the file is one again
    let color = |c: &String, th: Option<(u8, i32)>| match th {
        Some((i, t)) if book::theme::resolve(theme, i, t as f32 / 1000.0) == *c => match t {
            0 => format!("theme=\"{i}\""),
            t => format!("theme=\"{i}\" tint=\"{}\"", t as f32 / 1000.0),
        },
        _ => format!("rgb=\"FF{c}\""),
    };
    // The order inside `font` is fixed (b, i, strike, u, color): Excel refuses the
    // whole styles.xml otherwise
    let f = |on: Option<bool>, tag: &str| match on {
        Some(true) => format!("<{tag}/>"),
        Some(false) => format!("<{tag} val=\"0\"/>"),
        None => String::new(),
    };
    let font = format!(
        "{}{}{}{}{}",
        f(look.bold, "b"),
        f(look.italic, "i"),
        f(look.strike, "strike"),
        match look.underline {
            Some(true) => "<u/>".to_string(),
            Some(false) => "<u val=\"none\"/>".to_string(),
            None => String::new(),
        },
        look.color
            .as_ref()
            .map(|c| format!("<color {}/>", color(c, look.color_theme)))
            .unwrap_or_default(),
    );
    if !font.is_empty() {
        out.push_str(&format!("<font>{font}</font>"));
    }
    if let Some(code) = &look.number_format {
        // The number only has to be one of a custom format; it follows from the code, so that the
        // same code has the same number everywhere
        let id = code.bytes().fold(7u32, |n, b| n.wrapping_mul(31).wrapping_add(b as u32)) % 8000 + 1000;
        out.push_str(&format!("<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", esc(code)));
    }
    if let Some((pattern, c)) = &look.hatch {
        let ground = look.fill.as_ref().map_or(String::new(), |f| format!("<bgColor {}/>", color(f, look.fill_theme)));
        out.push_str(&format!("<fill><patternFill patternType=\"{pattern}\"><fgColor rgb=\"FF{c}\"/>{ground}</patternFill></fill>"));
    } else if let Some(f) = &look.fill {
        out.push_str(&format!(
            "<fill><patternFill><bgColor {}/></patternFill></fill>",
            color(f, look.fill_theme)
        ));
    }
    if look.edges.iter().any(|e| e.is_some()) {
        out.push_str("<border>");
        // The order of the schema: left, right, top, bottom (18.8.4)
        for (name, k) in [("left", 2), ("right", 3), ("top", 0), ("bottom", 1)] {
            match look.edges[k] {
                None => {}
                Some(e) if !e.on => out.push_str(&format!("<{name}/>")),
                Some(e) => {
                    let c = e.color.map_or("auto=\"1\"".to_string(), |c| format!("rgb=\"FF{c:06X}\""));
                    out.push_str(&format!("<{name} style=\"{}\"><color {c}/></{name}>", e.style.xlsx()));
                }
            }
        }
        out.push_str("</border>");
    }
    out
}

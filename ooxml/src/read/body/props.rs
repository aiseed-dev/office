//! The elements that mean the same with and without content: the properties of a run, a paragraph
//! and a table, and the marks in the text.
//!
//! `<w:b/>` and `<w:b></w:b>` are one element (XML 1.0, 3.1). Word writes the first form, other
//! programs also the second, so [`BodyReader::start`] and [`BodyReader::empty`] both come here.
//! A property that only one of them knew was lost in the files of the other kind.
use super::*;

type Elem<'a> = BytesStart<'a>;

/// `w:val="0"` and `"false"` turn a property off; without `w:val` it is on
fn not_off(e: &Elem<'_>) -> bool {
    !matches!(attr(e, "val").as_deref(), Some("0") | Some("false"))
}

fn number(e: &Elem<'_>, name: &str) -> Option<f32> {
    attr(e, name).and_then(|v| v.parse().ok())
}

/// The colour of `w:fill` or `w:color`; `auto` is no colour of its own
fn colour(e: &Elem<'_>, name: &str) -> Option<String> {
    attr(e, name).filter(|v| !v.is_empty() && v != "auto")
}

impl BodyReader {
    /// Reads the element when it is one of these. False when it is another
    pub(super) fn shared(&mut self, g: &Given<'_>, e: &Elem<'_>, n: &[u8]) -> bool {
        self.run_property(e, n)
            || self.para_property(g, e, n)
            || self.table_property(e, n)
            || self.row_property(e, n)
            || self.cell_property(e, n)
            || self.mark_in_text(e, n)
    }

    /// The children of `w:rPr`
    fn run_property(&mut self, e: &Elem<'_>, n: &[u8]) -> bool {
        if !self.in_rpr {
            return false;
        }
        match n {
            b"sz" => {
                if let Some(h) = number(e, "val") {
                    self.size_pt = Some(h / 2.0);
                    // the paragraph mark's own size (`w:pPr/w:rPr`)
                    if self.in_ppr { self.mark_pt = self.size_pt; }
                }
            }
            b"rFonts" => self.fonts(e),
            // `w:val="0"` says "not bold", so it is not enough that the element is there. **That it
            // is there is remembered too**: a run that says nothing takes the style's look, and one
            // that says no puts the style's look off
            b"b" => { self.fmt.bold = on(e); self.fmt.explicit.bold = true }
            b"i" => { self.fmt.italic = on(e); self.fmt.explicit.italic = true }
            b"u" => {
                self.fmt.underline = attr(e, "val").as_deref() != Some("none");
                self.fmt.explicit.underline = true;
                // A plain single line is what the model writes by itself
                self.fmt.u_kept = kept_attrs(e, &["val", "color", "themeColor", "themeTint", "themeShade"], None)
                    .filter(|k| k.attrs.iter().any(|(n, v)| !(n == "w:val" && v == "single")));
            }
            b"strike" => { self.fmt.strike = on(e); self.fmt.explicit.strike = true }
            b"caps" => self.fmt.caps = on(e),
            b"snapToGrid" if !self.in_ppr => self.fmt.no_snap = !on(e),
            b"noProof" if !self.in_ppr => self.fmt.no_proof = on(e),
            b"webHidden" if !self.in_ppr => self.fmt.web_hidden = on(e),
            // The space between the letters, in 1/20 pt (`w:spacing` of a paragraph is the height
            // of its lines)
            b"spacing" => self.fmt.spacing_pt = number(e, "val").map(|v| v / 20.0).unwrap_or(0.0),
            // The width of the letters in percent
            b"w" => self.fmt.w_pct = number(e, "val").unwrap_or(0.0),
            b"color" => {
                self.fmt.color = colour(e, "val");
                self.fmt.explicit.color = true;
                self.fmt.color_kept = kept_attrs(e, &["themeColor", "themeTint", "themeShade"], self.fmt.color.clone());
            }
            // Font kerning from this size up (half-points, 17.3.2.19)
            b"kern" => self.fmt.kern = number(e, "val").map(|h| h / 2.0),
            b"vertAlign" => match attr(e, "val").as_deref() {
                Some("superscript") => self.fmt.superscript = true,
                Some("subscript") => self.fmt.subscript = true,
                _ => {}
            },
            b"highlight" => self.fmt.highlight = attr(e, "val").filter(|v| v != "none"),
            // The name of a character style; what it means stands in styles.xml
            b"rStyle" => self.fmt.style_id = attr(e, "val").filter(|v| !v.is_empty()),
            _ => return false,
        }
        true
    }

    /// `w:rFonts`. **The face of the Japanese text and the one of the Latin text are two**: with
    /// one face for both, a run that only says `w:hAnsi="Times New Roman"` measured its Japanese
    /// text in Times, and a full-width space was half as wide (2026-09-09).
    /// `w:hint="eastAsia"` says that half-width letters take the Japanese face too
    fn fonts(&mut self, e: &Elem<'_>) {
        let face = |name: &str| attr(e, name).filter(|s| !s.is_empty());
        self.font_ea = face("eastAsia");
        self.font_latin = attr(e, "ascii").or_else(|| attr(e, "hAnsi")).filter(|s| !s.is_empty());
        self.hint_ea = attr(e, "hint").as_deref() == Some("eastAsia");
        // ASCII text takes `w:ascii` only (17.3.2.26); a run with the hint and with
        // `w:hAnsi` alone has no face of its own for it
        if self.hint_ea && self.font_ea.is_none() && face("ascii").is_none() {
            self.font_latin = None;
        }
        self.fmt.hint_ea = self.hint_ea;
        self.fmt.fonts_kept = kept_attrs(e, RFONTS_ATTRS, None);
        if let Some(c) = face("cs") {
            self.fmt.cs.get_or_insert_with(Default::default).font = Some(c);
        }
        self.font = choose_font("", &self.font_ea, &self.font_latin, self.hint_ea);
        if self.in_ppr { self.mark_font = self.font.clone(); }
    }

    /// The children of `w:pPr` (some of them have the name of a run property, so the run
    /// properties of the paragraph mark come first, in [`BodyReader::run_property`])
    fn para_property(&mut self, g: &Given<'_>, e: &Elem<'_>, n: &[u8]) -> bool {
        if matches!(n, b"top" | b"bottom" | b"left" | b"right" | b"between") && self.in_pbdr {
            self.para_side(e, n);
            return true;
        }
        if !self.in_ppr {
            return false;
        }
        match n {
            b"ilvl" => {
                self.ilvl_seen = true;
                self.ilvl = attr(e, "val").and_then(|v| v.parse().ok()).unwrap_or(0).min(8);
            }
            b"numId" => self.list_number(g, e),
            b"pStyle" => {
                if let Some(v) = attr(e, "val") {
                    self.pstyle = style_of(&v);
                    // A style whose part we do not know keeps its name
                    self.pstyle_id = Some(typeset::canonical_style_name(&v).to_string());
                }
            }
            // **`w:outlineLvl` does not make a heading.** In Word it only tells the level in the
            // table of contents, and changes no format. As a heading the paragraph got the space
            // and the size of one, and the save wrote another `w:pStyle` (2026-09-09)
            b"outlineLvl" => {}
            b"framePr" => {
                self.dropcap = matches!(attr(e, "dropCap").as_deref(), Some("drop") | Some("margin"));
                self.frame_pr = (!self.dropcap).then(|| element_as_written(e));
            }
            b"keepNext" if !self.in_rpr => self.keep_next = Some(on(e)),
            b"keepLines" if !self.in_rpr => self.keep_lines = Some(on(e)),
            b"contextualSpacing" if !self.in_rpr => self.contextual = Some(on(e)),
            b"widowControl" => self.widow_control = Some(on(e)),
            b"pageBreakBefore" => self.page_break_before = on(e),
            b"ind" => {
                // The level of the paragraph's own list stands under what the element states
                // (`w:numPr` comes before `w:ind` in `w:pPr`)
                let level = self.list_id.and_then(|n| g.descent.get(&(n, self.ilvl))).map(|l| (l.0, -l.1));
                let ind = read_ind(e, level);
                self.indent_explicit = ind.stated;
                self.indent = ind.steps;
                [self.left_twips, self.right_twips, self.first_line] = ind.twips;
                self.first_line_chars = ind.first_line_chars;
                self.ind_chars = ind.chars;
            }
            // (`w:snapToGrid` of a run is about the grid of the characters)
            b"snapToGrid" if !self.in_rpr => self.no_grid = Some(!on(e)),
            b"autoSpaceDE" if !self.in_rpr => self.auto_space_de = Some(on(e)),
            b"autoSpaceDN" if !self.in_rpr => self.auto_space_dn = Some(on(e)),
            b"spacing" => self.para_spacing(e),
            b"jc" => {
                self.align_explicit = true;
                if let Some(v) = attr(e, "val") { self.align = Align::from_docx(&v); }
            }
            // (`w:shd` of a cell is in [`BodyReader::cell_property`])
            b"shd" if !self.in_rpr && !self.in_tcpr => {
                self.shade = colour(e, "fill");
                self.para_rev.shd_kept = kept_shd(e, self.shade.clone());
            }
            // The box comes with the first side that is drawn: ONLYOFFICE writes an empty
            // `<w:pBdr></w:pBdr>` in every paragraph
            b"pBdr" => self.in_pbdr = true,
            _ => return false,
        }
        true
    }

    fn para_spacing(&mut self, e: &Elem<'_>) {
        (self.line_spacing, self.line_pt) = line_multiple(number(e, "line"), attr(e, "lineRule"));
        // A multiple of the line the paragraph states itself,
        // a single line included (17.3.1.33)
        self.line_explicit = self.line_spacing > 0.0;
        // The space above and below the paragraph (twips)
        let pt = |n: &str| number(e, n).map(|v| v / 20.0);
        self.space_before_pt = pt("before").unwrap_or(0.0).max(0.0);
        self.space_after_pt = pt("after").unwrap_or(0.0).max(0.0);
        // Word decides the automatic space, and does not use `w:before` then
        // (typeset::Paragraph::auto_before)
        self.auto_before = attr(e, "beforeAutospacing").map(|v| on_str(&v));
        self.auto_after = attr(e, "afterAutospacing").map(|v| on_str(&v));
        self.before_explicit = attr(e, "before").is_some();
        self.after_explicit = attr(e, "after").is_some();
        // `w:beforeLines` and `w:afterLines` (17.3.1.33), kept for the save
        self.para_rev.spacing_lines =
            kept_attrs(e, &["beforeLines", "afterLines"], Some(spacing_key(self.space_before_pt, self.space_after_pt)));
    }

    /// `w:numId`
    fn list_number(&mut self, g: &Given<'_>, e: &BytesStart<'_>) {
        let n: Option<u32> = attr(e, "val").and_then(|v| v.parse().ok());
        self.list_id = n.filter(|n| *n > 0);
        self.list_off = n == Some(0);
        // 段の字下げ(numbering.xml の `w:ind`)を既定として当てる。
        // 段落自身の `w:ind` は後に来るので、あれば上書きされる
        if let Some((left, hang, no_tab)) = n.and_then(|n| g.descent.get(&(n, self.ilvl)).copied()) {
            self.left_twips = left;
            self.first_line = -hang;
            self.list_no_tab = no_tab;
        }
        // **文書が決めた印を先に引きます**(2026-08-31)。
        // 無い docx は今までどおり numId の決め打ちです
        self.list_text = n.and_then(|n| g.mark_of.get(&(n, self.ilvl)).cloned()).map(
            |(t, number_of, rgb_hex, shape_text)| {
                self.list = if number_of { ListKind::Number } else { ListKind::Bullet };
                self.list_color = rgb_hex.color;
                self.list_size_pt = rgb_hex.size_pt;
                self.list_jc = rgb_hex.jc;
                self.list_fmt = Some(shape_text);
                t
            },
        );
        // A list of ours that came from a multilevel tile of the gallery is
        // that preset again (its levels count and look as the gallery shows)
        if let Some((pid, ..)) = n.and_then(|n| g.mark_of.get(&(n, PRESET_KEY))) {
            self.list_id = n.zip(pid.parse::<u8>().ok()).map(|(n, id)| typeset::preset_list_id(id, n));
        }
        if self.list_text.is_none() {
            self.list = match n {
                Some(2) => ListKind::Number,
                Some(0) | None => ListKind::None,
                _ => ListKind::Bullet,
            };
        }
    }

    /// `w:top`, `w:bottom`, `w:left`, `w:right`, `w:between`
    fn para_side(&mut self, e: &BytesStart<'_>, n: &[u8]) {
        // The pen of the side as stated, `none` included (CT_PBdr order:
        // top, left, bottom, right, between)
        let at = match n {
            b"top" => 0,
            b"left" => 1,
            b"bottom" => 2,
            b"right" => 3,
            _ => 4,
        };
        self.para_border.pens[at] = border_pen(e);
        if !matches!(attr(e, "val").as_deref(), Some("none") | Some("nil")) {
            self.boxed = true;
            let b = &mut self.para_border;
            // `w:space` は pt そのもの、`w:sz` は 1/8 pt
            if let Some(v) = attr(e, "space").and_then(|v| v.parse::<f32>().ok()) {
                b.space_pt = b.space_pt.max(v);
            }
            if let Some(v) = attr(e, "sz").and_then(|v| v.parse::<f32>().ok()) {
                b.w_pt = b.w_pt.max(v / 8.0);
            }
            match local(e.name().as_ref()) {
                b"top" => b.top = true,
                b"bottom" => b.bottom = true,
                b"left" => b.left = true,
                b"right" => b.right = true,
                _ => b.between = true,
            }
        }
    }

    /// The children of `w:tblPr`, and the grid of the table
    fn table_property(&mut self, e: &Elem<'_>, n: &[u8]) -> bool {
        let known = match n {
            b"gridCol" => true,
            b"jc" | b"tblStyle" | b"tblLook" | b"tblLayout" | b"tblOverlap" | b"tblpPr" | b"tblW" | b"tblInd" => self.in_tblpr,
            _ => false,
        };
        let Some(b) = self.stack.last_mut().filter(|_| known) else { return known };
        match n {
            // ECMA-376 Part 1, 17.4.16: an omitted `w` is a width
            // of zero. Skipping it lost the whole grid, and an
            // autofit table spread over the page instead of
            // taking its content's width (the circular's name
            // table, 2026-10-15)
            b"gridCol" => match attr(e, "w") {
                None => b.col_mm.push(0.0),
                Some(v) => b.col_mm.extend(v.parse::<f32>().ok().map(twip_mm)),
            },
            b"jc" => b.align = attr(e, "val").map(|v| Align::from_docx(&v)),
            b"tblStyle" => b.style = attr(e, "val").filter(|v| !v.is_empty()),
            // Which parts of the table style are used: each table chooses its heading row, bands ...
            b"tblLook" => {
                let on = |k: &str| attr(e, k).as_deref() == Some("1");
                b.look = typeset::TblLook {
                    first_row: on("firstRow"),
                    last_row: on("lastRow"),
                    first_col: on("firstColumn"),
                    last_col: on("lastColumn"),
                    no_h_band: on("noHBand"),
                    no_v_band: on("noVBand"),
                };
            }
            b"tblLayout" => b.fixed_layout = attr(e, "type").as_deref() == Some("fixed"),
            b"tblOverlap" => b.overlap_never = attr(e, "val").as_deref() == Some("never"),
            // A floating table. A place that counts from the paper or the margin (`w:vertAnchor`)
            // is not worked out yet: it floats without a shift
            b"tblpPr" => {
                b.float_pos = Some(float_pos_of(e));
                let text = !matches!(attr(e, "vertAnchor").as_deref(), Some("page") | Some("margin"));
                let y = number(e, "tblpY").unwrap_or(0.0);
                b.float_y = Some(if text { twip_mm(y) } else { 0.0 });
                b.float_x = match attr(e, "tblpXSpec").as_deref() {
                    Some("center") => Some(typeset::FloatX::Center),
                    Some("right") | Some("outside") => Some(typeset::FloatX::Right),
                    Some("left") | Some("inside") => Some(typeset::FloatX::Left),
                    _ => number(e, "tblpX").map(|x| typeset::FloatX::At(twip_mm(x).max(0.0))),
                };
            }
            // **The table's preferred width** (`w:tblW`, ECMA-376
            // 17.4.63). `pct` is in fiftieths of a percent, so
            // 5000 is 100%. `dxa` is twips, and it is the width
            // the author asked for even when it is wider than the
            // text area: Word's business plan template starts with
            // a 12600 twip table on a 504pt text area and lets it
            // run past both margins (2026-09-21)
            b"tblW" => match attr(e, "type").as_deref() {
                Some("pct") => b.width_pct = number(e, "w").map(|v| v / 50.0).filter(|v| *v > 0.0),
                Some("dxa") => b.width_mm = number(e, "w").filter(|v| *v > 0.0).map(twip_mm),
                _ => {}
            },
            _ => b.ind_twips = number(e, "w"),
        }
        true
    }

    /// The children of `w:trPr`
    fn row_property(&mut self, e: &Elem<'_>, n: &[u8]) -> bool {
        if !matches!(n, b"tblHeader" | b"cantSplit" | b"gridBefore" | b"gridAfter" | b"trHeight") {
            return false;
        }
        if self.stack.is_empty() {
            return true;
        }
        let count = || attr(e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
        match n {
            // The row is repeated on each page of the table
            b"tblHeader" => self.row_header = not_off(e),
            b"cantSplit" => self.row_keep = not_off(e),
            // **The empty grid columns before and after the cells of the row.** Without them
            // the cells began at the first grid column, a narrow one, and their text was broken
            // after every character (an application form of 54 pages, 2026-09-09)
            b"gridBefore" => self.row_grid_before = count(),
            b"gridAfter" => self.row_grid_after = count(),
            _ => {
                self.row_twips = attr(e, "val").and_then(|v| v.parse().ok());
                // `exact` does not grow with the text; `atLeast`, or nothing, is the least height
                self.row_exact = attr(e, "hRule").as_deref() == Some("exact");
            }
        }
        true
    }

    /// The children of `w:tcPr`
    fn cell_property(&mut self, e: &Elem<'_>, n: &[u8]) -> bool {
        match n {
            b"gridSpan" if !self.stack.is_empty() => {
                self.cell_span = attr(e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
            }
            b"vMerge" if !self.stack.is_empty() => {
                self.cell_vmerge = match attr(e, "val").as_deref() {
                    Some("restart") => VMerge::Start,
                    // (without `w:val` the merge goes on)
                    _ => VMerge::Continue,
                };
            }
            b"vAlign" if !self.stack.is_empty() => {
                self.cell_valign = Some(match attr(e, "val").as_deref() {
                    Some("center") => book::VAlign::Middle,
                    Some("bottom") => book::VAlign::Bottom,
                    _ => book::VAlign::Top,
                });
            }
            b"gridSpan" | b"vMerge" | b"vAlign" => {}
            // The text is spread over the width of the cell
            b"tcFitText" if self.in_tcpr => self.cell_fit = not_off(e),
            // The diagonals, for a cell that is not to be filled in
            b"tl2br" | b"tr2bl" if self.in_tc_borders => {
                let drawn = !matches!(attr(e, "val").as_deref(), Some("none") | Some("nil"));
                if n == b"tl2br" {
                    self.cell_borders.diag_down = drawn;
                    self.cell_borders.pens[4] = border_pen(e);
                } else {
                    self.cell_borders.diag_up = drawn;
                    self.cell_borders.pens[5] = border_pen(e);
                }
            }
            // **The cell's fill** (`w:tcPr/w:shd`, ECMA-376 17.4.32); a paragraph has one too
            b"shd" if self.in_tcpr => {
                self.cell_shade = Some(colour(e, "fill"));
                self.cell_shade_kept = kept_shd(e, self.cell_shade.clone().flatten());
            }
            _ => return false,
        }
        true
    }

    /// The marks and single characters in the text, and the colour of the page
    fn mark_in_text(&mut self, e: &Elem<'_>, n: &[u8]) -> bool {
        match n {
            // Bookmarks (ECMA-376 17.13.6): both marks are kept at the place
            // they have in the file ([`place_mark`])
            b"bookmarkStart" | b"bookmarkEnd" => {
                if let Some(m) = bookmark_mark(e, n == b"bookmarkStart") {
                    place_mark(m, &self.para, &mut self.para_marks, &mut self.pending_marks, &mut self.stack);
                }
            }
            // The range marks of moves and of custom XML changes
            b"moveFromRangeStart" | b"moveFromRangeEnd" | b"moveToRangeStart" | b"moveToRangeEnd"
            | b"customXmlInsRangeStart" | b"customXmlInsRangeEnd"
            | b"customXmlDelRangeStart" | b"customXmlDelRangeEnd"
            | b"customXmlMoveFromRangeStart" | b"customXmlMoveFromRangeEnd"
            | b"customXmlMoveToRangeStart" | b"customXmlMoveToRangeEnd" => {
                if let Some(m) = range_mark(e, n) {
                    place_mark(m, &self.para, &mut self.para_marks, &mut self.pending_marks, &mut self.stack);
                }
            }
            // A symbol of a font (`w:sym`, 17.3.3.30): the character `w:char` in the font `w:font`
            b"sym" if !self.in_ppr && !self.in_rpr => {
                let ch = attr(e, "char").and_then(|h| u32::from_str_radix(h.trim(), 16).ok()).and_then(char::from_u32);
                let face = attr(e, "font").filter(|f| !f.is_empty());
                if let (Some(p), Some(ch), Some(face)) = (self.para.as_mut(), ch, face) {
                    let mut f = self.fmt.clone();
                    f.sym_font = Some(face.clone());
                    p.push(Run { text: ch.to_string(), size_pt: self.size_pt, font: Some(face), fmt: f });
                }
            }
            // A non-breaking hyphen is an element (ECMA-376 17.3.3.18), read as U+2011
            b"noBreakHyphen" if !self.in_ppr && !self.in_rpr => {
                if let Some(p) = self.para.as_mut() {
                    p.push(Run { text: "\u{2011}".into(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() });
                }
            }
            b"footnoteReference" | b"endnoteReference" => {
                note_mark(e, n, &mut self.para, self.size_pt, &self.font, &self.fmt, &mut self.rep)
            }
            b"background" => self.doc.page_color = colour(e, "color"),
            _ => return false,
        }
        true
    }
}

//! The properties of a paragraph (`w:pPr`), in the order of CT_PPr (ECMA-376 17.3.1.26)

use quick_xml::events::{BytesEnd, BytesStart as BS};

use super::*;

type Out = Writer<Cursor<Vec<u8>>>;

/// Writes `w:pPr` when the paragraph has something to say
pub(super) fn write_ppr(w: &mut Out, p: &Paragraph) {
    // 段落の性質。既定のものは書かない — 余計な指定を増やさない
    let has_ppr = p.align != Align::Left
        || p.page_break_before
        || p.list != ListKind::None
        || p.indent > 0
        || p.first_line_twips != 0
        || (p.spacing() - 1.0).abs() > 0.001
        || p.shade.is_some()
        || p.rev.shd_kept.is_some()
        || p.rev.spacing_lines.is_some()
        || p.boxed
        // 節の区切りだけを持つ段落もある(区切り用の空段落)。
        // ここを足し忘れると pPr ごと書かれず、**区切りが黙って消える**
        || p.sect.is_some()
        || p.style != ParaStyle::Body
        // **段落の前後の空き**(2026-08-15)。ここを足さないと pPr ごと
        // 書かれず、空きだけを持つ段落で黙って消える — 上の
        // 「区切りが黙って消える」と同じ抜け方
        || p.space_before_pt > 0.0
        || p.space_after_pt > 0.0
        // **行の高さを書くときも pPr が要ります。** これを足さないと、
        // 何も飾りの無い普通の段落だけ pPr ごと書かれず、行の高さが
        // 入りません(2026-08-29 に 200 段落の文書で、見出し1つにしか
        // 入っていないのを見て気づきました)
        || NEW_DOC.with(|c| c.get())
        || !p.tab_stops.is_empty()
        || !p.tab_clears.is_empty()
        || p.frame_pr.is_some()
        || p.cnf_style.is_some()
        || p.style_id.is_some()
        // The properties below are held by the model and were written
        // only when something else made a `w:pPr` (2026-10-21, ECMA-376
        // 17.3.1: keepNext .15, jc .13, widowControl .44, snapToGrid
        // .32, spacing .33, ind .12, pBdr .24, numPr .19)
        || p.keep_next.is_some()
        || p.keep_lines.is_some()
        || p.contextual_spacing.is_some()
        || p.line_explicit
        // A line height in points (`w:lineRule` exact or atLeast) on a paragraph
        // with nothing else to write was dropped with its `w:pPr`
        || p.line_pt.is_some()
        || p.widow_control.is_some()
        || p.no_grid.is_some()
        || p.align_explicit
        || p.indent_explicit || p.ind_chars.is_some()
        || p.left_twips != 0
        || p.right_twips != 0
        || p.first_line_chars.is_some()
        || p.border.present()
        || p.border.stated()
        || p.auto_before.is_some()
        || p.auto_after.is_some()
        || p.before_explicit
        || p.after_explicit
        || p.auto_space_de.is_some()
        || p.auto_space_dn.is_some()
        || p.flags != typeset::ParaFlags::default()
        || p.list_off
        // Tracked changes of the paragraph (ECMA-376 17.13.5): the state of its
        // mark, the old properties, numbering that was changed
        || !p.rev.mark.is_empty()
        || p.rev.mark_rpr.as_ref().is_some_and(|m| !m.xml.is_empty())
        || p.rev.mark_rpr_change.is_some()
        || p.rev.ppr_change.is_some()
        || !p.rev.num.is_empty()
        || (p.runs.iter().all(|r| r.text.is_empty()) && p.runs.first().is_some_and(|r| r.font.is_some() || r.size_pt.is_some() || r.fmt != typeset::CharFormat::default()))
        || p.mark.as_deref().is_some_and(|m| m.fmt != typeset::CharFormat::default());
    if !has_ppr {
        return;
    }
    w.write_event(Event::Start(BS::new("w:pPr"))).unwrap();
    // 段落のスタイル(pPr の先頭に置く — スキーマの並び)。
    // **原文の styleId が第一** — 役割を知らない名前も、日本語版
    // Word の "1" も、読んだままを返す(2026-08-12 発注者確定)
    if let Some(id) = &p.style_id {
        let mut st = BS::new("w:pStyle");
        st.push_attribute(("w:val", id.as_str()));
        w.write_event(Event::Empty(st)).unwrap();
    } else {
        match p.style {
            ParaStyle::Heading(n) => {
                let mut st = BS::new("w:pStyle");
                st.push_attribute(("w:val", format!("Heading{n}").as_str()));
                w.write_event(Event::Empty(st)).unwrap();
            }
            ParaStyle::Toc(n) => {
                let mut st = BS::new("w:pStyle");
                st.push_attribute(("w:val", format!("TOC{n}").as_str()));
                w.write_event(Event::Empty(st)).unwrap();
            }
            ParaStyle::Tof => {
                let mut st = BS::new("w:pStyle");
                st.push_attribute(("w:val", "TableofFigures"));
                w.write_event(Event::Empty(st)).unwrap();
            }
            ParaStyle::Quote => {
                let mut st = BS::new("w:pStyle");
                st.push_attribute(("w:val", "Quote"));
                w.write_event(Event::Empty(st)).unwrap();
            }
            // 文書の表題。Word の「表題」(Title)に当たる
            ParaStyle::Title => {
                let mut st = BS::new("w:pStyle");
                st.push_attribute(("w:val", "Title"));
                w.write_event(Event::Empty(st)).unwrap();
            }
            ParaStyle::Body => {}
        }
    }
    // Keep with the next paragraph (`w:keepNext`, ECMA-376 17.3.1.15). Read
    // and held in the model, and never written: 314 places of 4 files
    // lost it on saving (2026-10-21). The order of the children of
    // `w:pPr` is that of CT_PPrBase (17.3.1.26): pStyle, keepNext,
    // keepLines, pageBreakBefore, framePr, widowControl, numPr, pBdr,
    // shd, tabs, autoSpaceDE, autoSpaceDN, snapToGrid, spacing, ind, jc,
    // outlineLvl, then sectPr
    // `w:keepNext` and `w:keepLines` (17.3.1.15, 17.3.1.14) are
    // three-valued: a paragraph that states an explicit off writes
    // `w:val="0"`, which cancels the style's
    for (tag, v) in [("w:keepNext", p.keep_next), ("w:keepLines", p.keep_lines)] {
        if let Some(v) = v {
            let mut e = BS::new(tag);
            if !v {
                e.push_attribute(("w:val", "0"));
            }
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
    // Word does not start a new page for `w:pageBreakBefore` on the paragraph that
    // ends a section (it holds the `w:sectPr`); a page break at the head of its
    // content does (checked with Word 16.0.20527, 2026-11-04: a template whose
    // chapters start after a page break and a continuous section break lost three
    // page breaks and one page)
    if p.page_break_before && p.sect.is_none() {
        w.write_event(Event::Empty(BS::new("w:pageBreakBefore"))).unwrap();
    }
    // The frame the paragraph stands in (`w:framePr`, 17.3.1.11), as the file wrote it
    if let Some(f) = &p.frame_pr {
        let _ = w.get_mut().write_all(f.as_bytes());
    }
    // `w:widowControl` (17.3.1.44): on is the default of Word, and a paragraph
    // that says it either way is written back as it said
    if let Some(v) = p.widow_control {
        let mut e = BS::new("w:widowControl");
        if !v {
            e.push_attribute(("w:val", "0"));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    numbering(w, p);
    borders(w, p);
    shade_and_tabs(w, p);
    line_rules(w, p);
    spacing(w, p);
    indents(w, p);
    alignment(w, p);
    mark(w, p);
    // 節の区切りを原文のまま返す。**pPr の一番後ろ**に置く —
    // スキーマ(CT_PPr)で sectPr は rPr の次、pPrChange の前と
    // 決まっていて、順を守らないと Word が開けない
    if let Some(sb) = &p.sect {
        let _ = w.get_mut().write_all(sb.raw.as_bytes());
    }
    // The properties before the change (`w:pPrChange`, 17.13.5.29), last
    if let Some(pc) = &p.rev.ppr_change {
        let x = super::super::revision::element_xml(pc, super::super::revision::next_id());
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    w.write_event(Event::End(BytesEnd::new("w:pPr"))).unwrap();
}

/// The numbering of the paragraph (`w:numPr`, ECMA-376 17.3.1.19)
fn numbering(w: &mut Out, p: &Paragraph) {
    // `w:numberingChange` and `w:ins` of the numbering (CT_NumPr, 17.9.17)
    let num_rev_xml: String = p.rev.num.iter()
        .map(|r| super::super::revision::element_xml(r, super::super::revision::next_id()))
        .collect();
    if p.list != ListKind::None {
        w.write_event(Event::Start(BS::new("w:numPr"))).unwrap();
        let mut lv = BS::new("w:ilvl");
        // The level the file stated while the indent is still what it was
        // when read (`indent` is the larger of the level and the indent);
        // an indent that was changed since is the new level
        let level = match p.list_level {
            Some(l) if l.indent_at_read == p.indent => l.level,
            _ => p.indent.min(8),
        };
        lv.push_attribute(("w:val", level.to_string().as_str()));
        w.write_event(Event::Empty(lv)).unwrap();
        let mut id = BS::new("w:numId");
        // The list the paragraph read, when the package keeps the
        // numbering it was read from; else the two this writer makes
        let orig = ORIG_NUM.with(|c| c.get());
        let nid = match p.list_id {
            Some(n) if typeset::is_own_list_id(n) => {
                spec_num_id(own_list_index(n, level, ListSpec::of(p, true)), orig).to_string()
            }
            Some(n) if orig && typeset::preset_of_list_id(n).is_none() => n.to_string(),
            _ => match ListSpec::of(p, orig) {
                Some(spec) => spec_num_id(list_spec_index(spec), orig).to_string(),
                None => (if p.list == ListKind::Number { "2" } else { "1" }).to_string(),
            },
        };
        id.push_attribute(("w:val", nid.as_str()));
        w.write_event(Event::Empty(id)).unwrap();
        let _ = w.get_mut().write_all(num_rev_xml.as_bytes());
        w.write_event(Event::End(BytesEnd::new("w:numPr"))).unwrap();
    } else if p.list_off {
        // Keep the removal of the style's numbering (`w:numId
        // w:val="0"`, ECMA-376 17.9.19); without it the style's
        // bullet comes back when the file is opened again
        w.write_event(Event::Start(BS::new("w:numPr"))).unwrap();
        // The level the paragraph stated beside the `0` (CT_NumPr: ilvl, numId)
        if let Some(l) = p.list_level {
            let mut lv = BS::new("w:ilvl");
            lv.push_attribute(("w:val", l.level.to_string().as_str()));
            w.write_event(Event::Empty(lv)).unwrap();
        }
        let mut id = BS::new("w:numId");
        id.push_attribute(("w:val", "0"));
        w.write_event(Event::Empty(id)).unwrap();
        let _ = w.get_mut().write_all(num_rev_xml.as_bytes());
        w.write_event(Event::End(BytesEnd::new("w:numPr"))).unwrap();
    } else if !p.rev.num.is_empty() {
        w.write_event(Event::Start(BS::new("w:numPr"))).unwrap();
        let _ = w.get_mut().write_all(num_rev_xml.as_bytes());
        w.write_event(Event::End(BytesEnd::new("w:numPr"))).unwrap();
    }
}

/// The line numbers and the borders (`w:suppressLineNumbers`, `w:pBdr`)
fn borders(w: &mut Out, p: &Paragraph) {
    // `w:suppressLineNumbers` (17.3.1.35), after `w:numPr`
    if let Some(v) = p.flags.suppress_line_numbers {
        let mut e = BS::new("w:suppressLineNumbers");
        e.push_attribute(("w:val", if v { "1" } else { "0" }));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // Paragraph borders (`w:pBdr`, 17.3.1.24): the pens the file stated
    // while the model agrees with them; else the sides the model holds
    // with its one width and one space, each `single` and `auto`. A
    // paragraph that is only `boxed` (the screen's switch) gets the
    // four sides
    let sides = if p.border.present() || p.border.stated() {
        Some(p.border)
    } else if p.boxed {
        Some(typeset::ParaBorder { space_pt: 4.0, w_pt: 0.5, ..typeset::ParaBorder::boxed_all() })
    } else {
        None
    };
    if let Some(bd) = sides {
        w.write_event(Event::Start(BS::new("w:pBdr"))).unwrap();
        // The pens the file stated, `none` sides included, while the model
        // still agrees with them
        let stated = if p.border.present() || p.border.stated() { p.border.pens_to_write() } else { None };
        if let Some(pens) = stated {
            for (side, pen) in ["top", "left", "bottom", "right", "between"].into_iter().zip(pens) {
                if let Some(pen) = pen {
                    let tag = format!("w:{side}");
                    let mut b = BS::new(tag.as_str());
                    for (k, v) in pen.attrs() {
                        b.push_attribute((k, v.as_str()));
                    }
                    w.write_event(Event::Empty(b)).unwrap();
                }
            }
        }
        // Else from the fields (CT_PBdr: top, left, bottom, right, between)
        for (side, on) in [("top", bd.top), ("left", bd.left), ("bottom", bd.bottom),
                           ("right", bd.right), ("between", bd.between)] {
            if !on || stated.is_some() {
                continue;
            }
            let tag = format!("w:{side}");
            let mut b = BS::new(tag.as_str());
            b.push_attribute(("w:val", "single"));
            if bd.w_pt > 0.0 {
                b.push_attribute(("w:sz", ((bd.w_pt * 8.0).round() as i64).max(2).to_string().as_str()));
            }
            b.push_attribute(("w:space", (bd.space_pt.round() as i64).max(0).to_string().as_str()));
            b.push_attribute(("w:color", if p.border.present() { "auto" } else { "000000" }));
            w.write_event(Event::Empty(b)).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("w:pBdr"))).unwrap();
    }
}

/// The background and the tab stops (`w:shd`, `w:tabs`)
fn shade_and_tabs(w: &mut Out, p: &Paragraph) {
    // Background colour (`w:shd`, 17.3.1.31)
    // The pattern and the theme fill of the file stay while the fill is the one it stated
    let shd_kept = p.rev.shd_kept.as_ref().filter(|k| k.at == p.shade);
    if p.shade.is_some() || shd_kept.is_some() {
        let mut sh = BS::new("w:shd");
        if let Some(k) = shd_kept {
            for (n, v) in &k.attrs {
                sh.push_attribute((n.as_str(), v.as_str()));
            }
        }
        if !shd_kept.is_some_and(|k| k.attrs.iter().any(|(n, _)| n == "w:val")) {
            sh.push_attribute(("w:val", "clear"));
        }
        if !shd_kept.is_some_and(|k| k.attrs.iter().any(|(n, _)| n == "w:color")) {
            sh.push_attribute(("w:color", "auto"));
        }
        sh.push_attribute(("w:fill", p.shade.as_deref().unwrap_or("auto")));
        w.write_event(Event::Empty(sh)).unwrap();
    }
    // **The paragraph's own tab stops** (`w:tabs`, ECMA-376 17.3.1.38),
    // after `w:shd` and before `w:spacing` and `w:ind` in the order of
    // `CT_PPrBase`. They were never written, so saving moved every
    // tab to the default stops: the date of the Tokyo Hello Work
    // resume, sent to a right stop at 7655 twips, sat right after
    // the title (2026-09-23)
    if !p.tab_stops.is_empty() || !p.tab_clears.is_empty() {
        w.write_event(Event::Start(BS::new("w:tabs"))).unwrap();
        // The stops as the paragraph lists them, then the ones it takes away
        let mut at: Vec<(i32, Option<&typeset::TabStop>)> = p.tab_stops.iter().map(|t| (t.twips, Some(t))).collect();
        at.extend(p.tab_clears.iter().filter(|c| !p.tab_stops.iter().any(|t| t.twips == **c)).map(|c| (*c, None)));
        for (pos, t) in at {
            let Some(t) = t else {
                let mut e = BS::new("w:tab");
                e.push_attribute(("w:val", "clear"));
                e.push_attribute(("w:pos", pos.to_string().as_str()));
                w.write_event(Event::Empty(e)).unwrap();
                continue;
            };
            let mut e = BS::new("w:tab");
            let val = match t.kind {
                typeset::TabKind::Left => "left",
                typeset::TabKind::Center => "center",
                typeset::TabKind::Right => "right",
                typeset::TabKind::Decimal => "decimal",
            };
            e.push_attribute(("w:val", val));
            if let Some(l) = t.leader {
                let the_name = match l {
                    '.' => "dot",
                    '\u{00B7}' => "middleDot",
                    '-' => "hyphen",
                    _ => "underscore",
                };
                e.push_attribute(("w:leader", the_name));
            }
            e.push_attribute(("w:pos", t.twips.to_string().as_str()));
            w.write_event(Event::Empty(e)).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("w:tabs"))).unwrap();
    }
}

/// The rules for breaking lines, from `w:suppressAutoHyphens` to `w:snapToGrid`
fn line_rules(w: &mut Out, p: &Paragraph) {
    // `w:suppressAutoHyphens` (17.3.1.34), after `w:tabs`
    if let Some(v) = p.flags.suppress_hyphens {
        let mut e = BS::new("w:suppressAutoHyphens");
        e.push_attribute(("w:val", if v { "1" } else { "0" }));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // The line breaking rules (ECMA-376 17.3.1.16 `w:kinsoku`, 17.3.1.45
    // `w:wordWrap`, 17.3.1.21 `w:overflowPunct`, 17.3.1.43
    // `w:topLinePunct`), in the order of CT_PPrBase: after `w:tabs`
    // and before `w:autoSpaceDE`. A paragraph that states one is
    // written back with its value, off included: it cancels the style's
    for (tag, v) in [
        ("w:kinsoku", p.flags.kinsoku), ("w:wordWrap", p.flags.word_wrap),
        ("w:overflowPunct", p.flags.overflow_punct), ("w:topLinePunct", p.flags.top_line_punct),
    ] {
        if let Some(v) = v {
            let mut e = BS::new(tag);
            e.push_attribute(("w:val", if v { "1" } else { "0" }));
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
    // The automatic space between East Asian text and Latin letters
    // or digits, as the paragraph said it (ECMA-376 17.3.1.2 and
    // 17.3.1.3, after `w:tabs` in `CT_PPrBase`). Dropped on saving,
    // a form that turns it off would get the space in Word
    for (tag, v) in [("w:autoSpaceDE", p.auto_space_de), ("w:autoSpaceDN", p.auto_space_dn)] {
        if let Some(v) = v {
            let mut e = BS::new(tag);
            e.push_attribute(("w:val", if v { "1" } else { "0" }));
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
    // The paragraph runs from right to left (`w:bidi`, 17.3.1.6), after
    // `w:autoSpaceDN` and before `w:snapToGrid`
    if let Some(v) = p.flags.bidi {
        let mut e = BS::new("w:bidi");
        e.push_attribute(("w:val", if v { "1" } else { "0" }));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // `w:adjustRightInd` (17.3.1.1), after `w:bidi`
    if let Some(v) = p.flags.adjust_right_ind {
        let mut e = BS::new("w:adjustRightInd");
        e.push_attribute(("w:val", if v { "1" } else { "0" }));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // Do not snap to the document grid (`w:snapToGrid` 0, 17.3.1.32)
    // A paragraph may state it on as well, to cancel the style's off
    if let Some(no_grid) = p.no_grid {
        let mut e = BS::new("w:snapToGrid");
        e.push_attribute(("w:val", if no_grid { "0" } else { "1" }));
        w.write_event(Event::Empty(e)).unwrap();
    }
}

/// The line spacing and the space around the paragraph (`w:spacing`, 17.3.1.33)
fn spacing(w: &mut Out, p: &Paragraph) {
    // 行間と**段落の前後の空き**。前は w:line だけ書いていたので、
    // Word の文書を開いて保存すると before / after が黙って消えていた
    // (2026-08-15)。twips = pt × 20
    let has_line_spacing = (p.spacing() - 1.0).abs() > 0.001;
    // **原本が高さそのものを言っていたら、そのまま書き戻します。**
    // 倍率に直して書くと、開き直したときに別の数になります
    let before = (p.space_before_pt * 20.0).round() as u32;
    let after = (p.space_after_pt * 20.0).round() as u32;
    // **新しく作った文書には行の高さを明に書きます。**
    //
    // 書かないと、開いた側が自分の既定を当てます。Word の「1行」は
    // 字の大きさの 1.15 倍ほど、こちらは 10.5pt に対して 6.4mm
    // (1.73 倍)なので、同じ文書が別の頁数に折れます。200 段落の
    // 文書で、こちらは5ページ・LibreOffice は3ページでした
    // (2026-08-29 に実際に変換して分かりました)。頁数がずれると、
    // ページに貼り付く図形の置き場も、目次の頁番号も狂います。
    //
    // **開いた元がある文書では書きません。** 原本が「1.5行」と
    // 言っているのを、こちらの mm に置き替えるのは書き替えです。
    // **倍率の指定がある段落は触りません。** 絶対の高さで書くと
    // 「1.5倍」という指定そのものが消え、開き直すと別の数になります
    // (2026-08-29 に往復の試験が落ちて気づきました)
    let line_tw = (NEW_DOC.with(|c| c.get()) && !has_line_spacing).then(|| {
        let lh = typeset::LINE_MM * p.spacing() * typeset::head_scale_of(p.style);
        (lh * 72.0 * 20.0 / 25.4).round() as u32
    });
    if has_line_spacing || p.line_explicit || before > 0 || after > 0 || line_tw.is_some()
        || p.line_pt.is_some() || p.before_explicit || p.after_explicit
        || p.auto_before.is_some() || p.auto_after.is_some() || p.rev.spacing_lines.is_some()
    {
        let mut sp = BS::new("w:spacing");
        // A `w:before` or `w:after` of 0 the paragraph stated takes away the
        // style's space, so it is written too
        if before > 0 || p.before_explicit {
            sp.push_attribute(("w:before", before.to_string().as_str()));
        }
        if after > 0 || p.after_explicit {
            sp.push_attribute(("w:after", after.to_string().as_str()));
        }
        // `w:beforeLines` and `w:afterLines` of the file (17.3.1.33), while the space is the one
        // it had when the file was read
        if let Some(k) = p.rev.spacing_lines.as_ref()
            .filter(|k| k.at.as_deref() == Some(spacing_key(p.space_before_pt, p.space_after_pt).as_str()))
        {
            for (n, v) in &k.attrs {
                sp.push_attribute((n.as_str(), v.as_str()));
            }
        }
        // Word's "automatic" space (17.3.1.33 beforeAutospacing and
        // afterAutospacing), in the three states the model holds
        for (name, v) in [("w:beforeAutospacing", p.auto_before), ("w:afterAutospacing", p.auto_after)] {
            if let Some(v) = v {
                sp.push_attribute((name, if v { "1" } else { "0" }));
            }
        }
        if let Some((pt, is_exact)) = p.line_pt {
            sp.push_attribute(("w:line", ((pt * 20.0).round() as i64).to_string().as_str()));
            sp.push_attribute(("w:lineRule", if is_exact { "exact" } else { "atLeast" }));
        } else if let Some(tw) = line_tw {
            // **`atLeast`(この高さ以上)にします。** `exact` だと、
            // 段落の中に大きい字があるとき Word が字を切ります。
            // 普通の本文では natural(字の 1.15 倍ほど)より
            // こちらの方が高いので、同じ高さになります
            sp.push_attribute(("w:line", tw.to_string().as_str()));
            sp.push_attribute(("w:lineRule", "atLeast"));
        } else if has_line_spacing || p.line_explicit {
            // A multiple of 1.0 is written only for a paragraph that stated it
            sp.push_attribute(("w:line", ((p.spacing() * 240.0).round() as u32).to_string().as_str()));
            sp.push_attribute(("w:lineRule", "auto"));
        }
        w.write_event(Event::Empty(sp)).unwrap();
    }
}

/// The indents (`w:ind`, 17.3.1.12)
fn indents(w: &mut Out, p: &Paragraph) {
    // A list item written with a definition of this writer's own (the two default lists, a
    // list with its own mark, a preset of the gallery) takes the indent of its level from
    // the numbering (17.9.23): the level is the paragraph's `indent`, and writing it as
    // `w:ind` as well would count it twice. A list of the original package keeps the
    // indent step as it was written
    let of_file = |n: u32| typeset::preset_of_list_id(n).is_none() && !typeset::is_own_list_id(n);
    let own_def = p.list != ListKind::None && !(ORIG_NUM.with(|c| c.get()) && p.list_id.is_some_and(of_file));
    let indent_step = if own_def { 0 } else { p.indent };
    if indent_step > 0 || p.left_twips != 0 || p.right_twips != 0 || p.first_line_twips != 0
        || p.first_line_chars.is_some() || p.indent_explicit || p.ind_chars.is_some()
    {
        let mut ind = BS::new("w:ind");
        // The twips as they were read (2026-08-30). Rounded to steps
        // first, saving alone would move the indent (one character
        // becoming two)
        if p.left_twips != 0 {
            ind.push_attribute(("w:left", p.left_twips.to_string().as_str()));
        } else if indent_step > 0 {
            ind.push_attribute(("w:left", (indent_step as u32 * 420).to_string().as_str()));
        }
        // The right indent (`w:right`, 17.3.1.12)
        if p.right_twips != 0 {
            ind.push_attribute(("w:right", p.right_twips.to_string().as_str()));
        }
        // The indents in characters the file wrote (`w:leftChars` and the others,
        // 17.3.1.12) go back with the twips next to them while the twips are what they
        // were when the file was read; Word takes the characters over the twips, so an
        // indent the app changed would not show if they were kept
        let chars = p.ind_chars.as_deref()
            .filter(|c| c.at == [p.left_twips, p.right_twips, p.first_line_twips]);
        // A 0 that is stated puts the style's indent away, and stays stated. (A 0 the file
        // gave in characters is written so below)
        let zero = |side: usize| {
            p.indent_explicit && !p.ind_open(side) && chars.is_none_or(|c| {
                c.zero[side] || ![c.left.is_some(), c.right.is_some(), c.first_line.is_some() || c.hanging.is_some()][side]
            })
        };
        if p.left_twips == 0 && indent_step == 0 && zero(0) {
            ind.push_attribute(("w:left", "0"));
        }
        if p.right_twips == 0 && zero(1) {
            ind.push_attribute(("w:right", "0"));
        }
        if p.first_line_twips == 0 && p.first_line_chars.is_none() && zero(2) {
            ind.push_attribute(("w:firstLine", "0"));
        }
        if let Some(v) = chars.and_then(|c| c.left) {
            ind.push_attribute(("w:leftChars", v.to_string().as_str()));
        }
        if let Some(v) = chars.and_then(|c| c.right) {
            ind.push_attribute(("w:rightChars", v.to_string().as_str()));
        }
        // The first line, in characters when the file said so (100 = one
        // character): the twips were worked out from the characters, and
        // writing both would make a reader take the twips and lose them.
        // Else in twips, a negative one is a hanging indent
        if let Some(c) = p.first_line_chars {
            let (name, v) = if c >= 0.0 { ("w:firstLineChars", c) } else { ("w:hangingChars", -c) };
            ind.push_attribute((name, (v.round() as i64).to_string().as_str()));
        } else if p.first_line_twips > 0 {
            ind.push_attribute(("w:firstLine", p.first_line_twips.to_string().as_str()));
        } else if p.first_line_twips < 0 {
            ind.push_attribute(("w:hanging", (-p.first_line_twips).to_string().as_str()));
        }
        if p.first_line_chars.is_none() {
            if let Some(v) = chars.and_then(|c| c.first_line) {
                ind.push_attribute(("w:firstLineChars", v.to_string().as_str()));
            }
            if let Some(v) = chars.and_then(|c| c.hanging) {
                ind.push_attribute(("w:hangingChars", v.to_string().as_str()));
            }
        }
        // The paragraph said `w:ind` and every value is 0: say so, or the
        // style's indent comes back (the model drops the style's whole
        // indent for a paragraph that states one)
        // An element the file wrote with no attribute at all stays so: stating 0
        // would put away the indent of the style, which Word keeps
        if ind.attributes().next().is_none() && !chars.is_some_and(|c| c.bare) {
            ind.push_attribute(("w:left", "0"));
            ind.push_attribute(("w:firstLine", "0"));
        }
        w.write_event(Event::Empty(ind)).unwrap();
    }
}

/// What follows the indents, from `w:contextualSpacing` to `w:cnfStyle`
fn alignment(w: &mut Out, p: &Paragraph) {
    // The space between paragraphs of one style (`w:contextualSpacing`,
    // 17.3.1.9), after `w:ind` and before `w:jc`
    if let Some(v) = p.contextual_spacing {
        let mut e = BS::new("w:contextualSpacing");
        if !v {
            e.push_attribute(("w:val", "0"));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    if p.align != Align::Left || p.align_explicit {
        let mut jc = BS::new("w:jc");
        jc.push_attribute(("w:val", p.align.as_docx()));
        w.write_event(Event::Empty(jc)).unwrap();
    }
    // The flow of the lines (`w:textDirection`, 17.3.1.41), after `w:jc`
    if let Some(d) = p.flags.text_dir {
        let mut e = BS::new("w:textDirection");
        e.push_attribute(("w:val", d.as_docx()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // `w:textAlignment` (17.3.1.39), after `w:textDirection`
    if let Some(v) = p.flags.text_align {
        let mut e = BS::new("w:textAlignment");
        e.push_attribute(("w:val", v.as_docx()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // 見出しの階層。スタイル定義(styles.xml)が無い文書でも
    // 見出しとして扱われるように、outlineLvl も付けておく
    // (a heading read from a file gets its level from the style unless the paragraph had
    // its own `w:outlineLvl`, 17.3.1.20)
    if let (ParaStyle::Heading(n), true) = (p.style, !p.flags.from_file || p.flags.outline_own) {
        let mut ol = BS::new("w:outlineLvl");
        ol.push_attribute(("w:val", (n - 1).to_string().as_str()));
        w.write_event(Event::Empty(ol)).unwrap();
    }
    // The conditional formatting mark of the file (`w:cnfStyle`, 17.3.1.8), the last of CT_PPrBase
    if let Some(x) = &p.cnf_style {
        let _ = w.get_mut().write_all(x.as_bytes());
    }
}

/// The run properties of the paragraph mark (`w:pPr/w:rPr`, 17.3.1.29)
fn mark(w: &mut Out, p: &Paragraph) {
    // The state of the paragraph mark (`w:pPr/w:rPr`, CT_ParaRPr 17.13.5.16:
    // `w:ins`, `w:del`, `w:moveFrom`, `w:moveTo`, then `w:rPrChange`).
    // After `w:outlineLvl` and before `w:sectPr` (CT_PPr)
    // The mark of an empty paragraph gives its line its height (17.3.1.29): the face and
    // the size of its empty run stand there, where a reader looks for them
    let empty_run = p.runs.iter().all(|r| r.text.is_empty()).then(|| p.runs.first()).flatten();
    // The mark's own run properties as the file wrote them. An empty paragraph whose face
    // or size the app has changed since is written from its run: the face and the size of
    // the file are put away, the rest stays
    let mut mark_x = String::new();
    if let Some(m) = &p.rev.mark_rpr {
        mark_x = m.xml.clone();
        if let Some(r) = empty_run {
            if r.font != m.font_at || r.size_pt != m.size_at {
                mark_x = strip_mark_face(&mark_x);
            }
        }
    }
    // A character button pressed at the end of a paragraph, or in an empty one, gives the mark
    // a look of its own: all of it is written (`w:b`, `w:i`, the colour ...), as Euro-Office does
    if mark_x.is_empty() {
        let looks = match empty_run {
            Some(r) => Some(r),
            None => p.mark.as_deref(),
        }
        .filter(|r| r.fmt != typeset::CharFormat::default());
        if let Some(r) = looks {
            let mut tw = Writer::new(Cursor::new(Vec::new()));
            write_rpr(&mut tw, r);
            let s = String::from_utf8_lossy(&tw.into_inner().into_inner()).to_string();
            mark_x = s.strip_prefix("<w:rPr>").and_then(|s| s.strip_suffix("</w:rPr>")).unwrap_or("").to_string();
        }
    }
    let mark_face_kept = ["<w:rFonts ", "<w:sz "].iter().any(|t| mark_x.contains(t));
    if let Some(r) = empty_run {
        if (r.font.is_some() || r.size_pt.is_some()) && !mark_face_kept {
            if let Some(f) = &r.font {
                mark_x.push_str(&format!(r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#, f = esc(f)));
            }
            if let Some(sz) = r.size_pt {
                let half = (sz * 2.0).round() as i32;
                mark_x.push_str(&format!(r#"<w:sz w:val="{half}"/><w:szCs w:val="{half}"/>"#));
            }
        }
    }
    if !mark_x.is_empty() || !p.rev.mark.is_empty() || p.rev.mark_rpr_change.is_some() {
        let mut x = String::from("<w:rPr>");
        for r in p.rev.mark.iter() {
            x.push_str(&super::super::revision::element_xml(r, super::super::revision::next_id()));
        }
        x.push_str(&mark_x);
        for r in p.rev.mark_rpr_change.iter() {
            x.push_str(&super::super::revision::element_xml(r, super::super::revision::next_id()));
        }
        x.push_str("</w:rPr>");
        let _ = w.get_mut().write_all(x.as_bytes());
    }
}

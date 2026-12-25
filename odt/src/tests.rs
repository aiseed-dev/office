use typeset::Block;

fn doc(body: &str, auto: &str) -> typeset::Document {
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb"><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"##
    );
    let styles = r##"<office:document-styles><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt" style:font-name="Serif"/></style:default-style></office:styles></office:document-styles>"##;
    super::parse(&content, styles, "").0
}

/// A body with the report of the reading
fn doc_report(body: &str) -> (typeset::Document, super::Report) {
    let content = format!(
        r##"<office:document-content><office:body><office:text>{body}</office:text></office:body></office:document-content>"##
    );
    super::parse(&content, "<x/>", "")
}

#[test]
fn paragraphs_runs_and_spaces() {
    let d = doc(
        r#"<text:p>  Hello   <text:span text:style-name="B">bold</text:span> world<text:s text:c="2"/>!  </text:p>"#,
        r#"<style:style style:name="B" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>"#,
    );
    let Block::Para(p) = &d.blocks[0] else { panic!("not a paragraph") };
    let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(text, "Hello bold world  ! ");
    assert!(p.runs.iter().any(|r| r.text == "bold" && r.fmt.bold));
    // The size comes from the default style: the run does not say it itself
    assert_eq!(p.runs[0].size_pt, None);
    let flat = typeset::theme::flatten_odf(&d);
    let Block::Para(p) = &flat.blocks[0] else { panic!("not a paragraph") };
    assert_eq!(p.runs[0].size_pt, Some(12.0));
}

#[test]
fn a_list_gives_its_marks_and_indents() {
    let d = {
        let content = r##"<office:document-content><office:automatic-styles><text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment fo:margin-left="1cm" fo:text-indent="-0.5cm"/></style:list-level-properties></text:list-level-style-number></text:list-style></office:automatic-styles><office:body><office:text><text:list text:style-name="L1"><text:list-item><text:p>one</text:p></text:list-item><text:list-item><text:p>two</text:p></text:list-item></text:list></office:text></office:body></office:document-content>"##;
        super::parse(content, "<x/>", "").0
    };
    let paras: Vec<&typeset::Paragraph> = d.blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).collect();
    assert_eq!(paras.len(), 2);
    assert_eq!(paras[0].list, typeset::ListKind::Number);
    assert_eq!(paras[0].list_text.as_deref(), Some("%1."));
    assert_eq!(paras[0].list_id, paras[1].list_id);
    assert_eq!((paras[0].left_twips, paras[0].first_line_twips), (567, -283));
}

#[test]
fn a_table_gives_its_columns_spans_and_borders() {
    let d = doc(
        r#"<table:table table:style-name="T"><table:table-column table:style-name="C" table:number-columns-repeated="2"/><table:table-row><table:table-cell table:style-name="X" table:number-columns-spanned="2"><text:p>wide</text:p></table:table-cell><table:covered-table-cell/></table:table-row><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row></table:table>"#,
        r##"<style:style style:name="T" style:family="table"><style:table-properties style:width="10cm"/></style:style><style:style style:name="C" style:family="table-column"><style:table-column-properties style:column-width="5cm"/></style:style><style:style style:name="X" style:family="table-cell"><style:table-cell-properties fo:border="0.5pt solid #000000" fo:background-color="#ff0000"/></style:style>"##,
    );
    let Block::Table(t) = &d.blocks[0] else { panic!("not a table") };
    assert_eq!(t.col_mm, vec![50.0, 50.0]);
    assert_eq!(t.width_mm, Some(100.0));
    assert_eq!(t.rows.len(), 2);
    assert_eq!(t.rows[0].len(), 1, "the covered cell is part of the span");
    assert_eq!(t.rows[0][0].col_span, 2);
    assert_eq!(t.rows[0][0].borders.top, Some(true));
    assert_eq!(t.rows[0][0].shade.as_deref(), Some("FF0000"));
}

/// `fo:keep-together` "always" on a table row keeps it whole across a page break; "auto" and
/// a row without the property do not
#[test]
fn a_row_that_keeps_together_does_not_break_across_pages() {
    let d = doc(
        r#"<table:table><table:table-column/><table:table-row table:style-name="K"><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row><table:table-row table:style-name="A"><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row></table:table>"#,
        r##"<style:style style:name="K" style:family="table-row"><style:table-row-properties fo:keep-together="always"/></style:style><style:style style:name="A" style:family="table-row"><style:table-row-properties fo:keep-together="auto"/></style:style>"##,
    );
    let Block::Table(t) = &d.blocks[0] else { panic!("not a table") };
    assert_eq!(t.row_keep, vec![true, false, false]);
    assert!(d.odf_source);
}

/// LibreOffice sets no widow and orphan control for a paragraph whose style does not state a count
/// of 2 or more (26.8.3.1, 2026-12-11)
#[test]
fn widows_and_orphans_are_on_only_when_the_style_asks_for_two() {
    let d = doc(
        r#"<text:p text:style-name="W">a</text:p><text:p text:style-name="O">b</text:p><text:p text:style-name="One">c</text:p><text:p>d</text:p>"#,
        r##"<style:style style:name="W" style:family="paragraph"><style:paragraph-properties fo:widows="2" fo:orphans="0"/></style:style><style:style style:name="O" style:family="paragraph"><style:paragraph-properties fo:orphans="3"/></style:style><style:style style:name="One" style:family="paragraph"><style:paragraph-properties fo:widows="1" fo:orphans="1"/></style:style>"##,
    );
    let on: Vec<Option<bool>> = d.blocks.iter().map(|b| match b { Block::Para(p) => p.widow_control, _ => None }).collect();
    assert_eq!(on, vec![Some(true), Some(true), Some(false), Some(false)]);
}

#[test]
fn the_page_and_its_header_come_from_the_master_page() {
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="1cm" fo:margin-bottom="2cm" fo:margin-left="2.5cm" fo:margin-right="3cm"/><style:header-style><style:header-footer-properties fo:min-height="0.5cm" fo:margin-bottom="0.3cm"/></style:header-style></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>H<text:page-number/></text:p></style:header></style:master-page></office:master-styles></office:document-styles>"##;
    let content = r##"<office:document-content><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>"##;
    let d = super::parse(content, styles, "").0;
    let pg = d.page.expect("page");
    assert_eq!((pg.w_mm, pg.h_mm, pg.left_mm, pg.right_mm), (210.0, 297.0, 25.0, 30.0));
    // The body starts under the height of the header; the space below it is part of the height
    assert!((pg.top_mm - 15.0).abs() < 0.01, "{}", pg.top_mm);
    assert_eq!(pg.header_mm, 10.0);
    let Block::Para(h) = &d.header.blocks[0] else { panic!("no header") };
    assert!(h.runs.iter().any(|r| r.text.contains(typeset::PAGE_MARK)));
}

#[test]
fn a_footnote_is_a_mark_in_the_text_and_a_note_of_the_document() {
    let d = doc(
        r#"<text:p>Text<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>The note.</text:p></text:note-body></text:note> more</text:p>"#,
        "",
    );
    assert_eq!(d.footnotes.len(), 1);
    assert!(!d.footnotes[0].endnote);
    assert_eq!(typeset::paras_text(&d.footnotes[0].paragraphs), "The note.");
    let Block::Para(p) = &d.blocks[0] else { panic!("not a paragraph") };
    let mark = p.runs.iter().find_map(|r| r.fmt.footnote.clone()).expect("no mark");
    assert_eq!(mark.id, d.footnotes[0].id);
}

#[test]
fn a_master_page_with_a_left_header_keeps_one_for_the_even_pages() {
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>right</text:p></style:header><style:header-left><text:p>left</text:p></style:header-left><style:footer><text:p>foot</text:p></style:footer></style:master-page></office:master-styles></office:document-styles>"##;
    let d = super::parse("<office:document-content><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>", styles, "").0;
    assert!(d.even_odd);
    assert_eq!(typeset::paras_text(&d.header.paragraphs), "right");
    assert_eq!(typeset::paras_text(&d.even_header.as_ref().expect("left header").paragraphs), "left");
    // The footer has no part of its own for the left pages: they share it
    assert_eq!(typeset::paras_text(&d.even_footer.as_ref().expect("shared footer").paragraphs), "foot");
    // A master page with none of them keeps the same header for every page
    let plain = styles.replace("<style:header-left><text:p>left</text:p></style:header-left>", "");
    let d = super::parse("<office:document-content><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>", &plain, "").0;
    assert!(!d.even_odd && d.even_header.is_none());
}

#[test]
fn the_first_page_has_its_own_header_and_a_paragraph_its_borders() {
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:background-color="#ffffe0"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>every</text:p></style:header><style:header-first><text:p>first</text:p></style:header-first></style:master-page></office:master-styles></office:document-styles>"##;
    let content = r##"<office:document-content><office:automatic-styles><style:style style:name="B" style:family="paragraph"><style:paragraph-properties fo:border-bottom="1pt solid #000000" fo:padding="2pt"/></style:style></office:automatic-styles><office:body><office:text><text:p text:style-name="B">x</text:p></office:text></office:body></office:document-content>"##;
    let d = super::parse(content, styles, "").0;
    assert!(d.title_pg);
    assert_eq!(typeset::paras_text(&d.first_header.as_ref().expect("first").paragraphs), "first");
    assert_eq!(typeset::paras_text(&d.header.paragraphs), "every");
    assert_eq!(d.page_color.as_deref(), Some("FFFFE0"));
    let Block::Para(p) = &d.blocks[0] else { panic!("not a paragraph") };
    assert!(p.border.bottom && !p.border.top);
    assert_eq!(p.border.w_pt, 1.0);
}

fn first_para(d: &typeset::Document) -> &typeset::Paragraph {
    d.blocks.iter().find_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).expect("a paragraph")
}

#[test]
fn line_break_and_punctuation_wrap_are_read() {
    let auto = r#"<style:style style:name="S" style:family="paragraph"><style:paragraph-properties style:line-break="strict" style:punctuation-wrap="hanging"/></style:style><style:style style:name="N" style:family="paragraph"><style:paragraph-properties style:line-break="normal" style:punctuation-wrap="simple"/></style:style><style:style style:name="Q" style:family="paragraph"/>"#;
    let d = doc(r#"<text:p text:style-name="S">a</text:p><text:p text:style-name="N">b</text:p><text:p text:style-name="Q">c</text:p>"#, auto);
    let ps: Vec<&typeset::Paragraph> = d.blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).collect();
    assert_eq!((ps[0].flags.kinsoku, ps[0].flags.overflow_punct), (Some(true), Some(true)));
    assert_eq!((ps[1].flags.kinsoku, ps[1].flags.overflow_punct), (Some(false), Some(false)));
    // left out: LibreOffice's strict and hanging, which the layout takes when nothing is stated
    assert_eq!((ps[2].flags.kinsoku, ps[2].flags.overflow_punct), (None, None));
    assert!(ps[2].flags.kinsoku_on() && ps[2].flags.overflow_on());
}

#[test]
fn the_default_style_can_state_the_line_break() {
    let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s"><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>"##;
    let styles = r##"<office:document-styles><office:styles><style:default-style style:family="paragraph"><style:paragraph-properties style:punctuation-wrap="simple" style:line-break="normal"/></style:default-style></office:styles></office:document-styles>"##;
    let d = super::parse(content, styles, "").0;
    // (The paragraph holds only what it states over its styles; the default style is put under it)
    assert_eq!((first_para(&d).flags.kinsoku, first_para(&d).flags.overflow_punct), (None, None));
    let flat = typeset::theme::flatten_odf(&d);
    let p = first_para(&flat);
    assert_eq!((p.flags.kinsoku, p.flags.overflow_punct), (Some(false), Some(false)));
}

#[test]
fn odf_text_takes_libreoffices_japanese_lists() {
    let d = doc("<text:p>x</text:p>", "");
    assert_eq!(d.kinsoku_rules, typeset::KinsokuRules::odf());
    assert!(d.kinsoku_rules.bars_start('ー') && !d.kinsoku_rules.bars_start('〜'));
}

fn settings(entries: &str) -> String {
    format!(
        r##"<office:document-settings xmlns:office="o" xmlns:config="c" xmlns:ooo="oo"><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item-map-indexed config:name="ForbiddenCharacters">{entries}</config:config-item-map-indexed></config:config-item-set></office:settings></office:document-settings>"##
    )
}

fn entry(lang: &str, country: &str, begin: &str, end: &str) -> String {
    format!(
        r##"<config:config-item-map-entry><config:config-item config:name="Language" config:type="string">{lang}</config:config-item><config:config-item config:name="Country" config:type="string">{country}</config:config-item><config:config-item config:name="Variant" config:type="string"/><config:config-item config:name="BeginLine" config:type="string">{begin}</config:config-item><config:config-item config:name="EndLine" config:type="string">{end}</config:config-item></config:config-item-map-entry>"##
    )
}

fn with_settings(settings: &str) -> typeset::Document {
    let content = r##"<office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>"##;
    super::parse_with_settings(content, "<x/>", "", settings).0
}

#[test]
fn the_documents_own_forbidden_characters_replace_the_lists() {
    // As LibreOffice writes them (read back from a document it saved)
    let d = with_settings(&settings(&entry("ja", "JP", "あ々", "い")));
    assert_eq!(d.kinsoku_rules.no_start.as_deref(), Some("あ々"));
    assert_eq!(d.kinsoku_rules.no_end.as_deref(), Some("い"));
    assert!(d.kinsoku_rules.bars_start('あ') && !d.kinsoku_rules.bars_start('ー'));
    // other lists of the odf setting stay
    assert_eq!(d.kinsoku_rules.hanging.as_deref(), Some("、。，．"));
    assert!(d.kinsoku_rules.uax14);
    // an empty ja-JP entry means no forbidden character, as in LibreOffice
    let d = with_settings(&settings(&entry("ja", "JP", "", "")));
    assert_eq!(d.kinsoku_rules.no_start.as_deref(), Some(""));
    assert!(!d.kinsoku_rules.bars_start('ー'));
    // an entry of another language, or with no country, is not used
    for e in [entry("zh", "CN", "あ", "い"), entry("ja", "", "あ", "い")] {
        let d = with_settings(&settings(&e));
        assert_eq!(d.kinsoku_rules, typeset::KinsokuRules::odf());
    }
    // the ja-JP entry is found among others
    let d = with_settings(&settings(&format!("{}{}", entry("zh", "CN", "x", "y"), entry("ja", "JP", "あ", "い"))));
    assert_eq!(d.kinsoku_rules.no_start.as_deref(), Some("あ"));
}

// ---- tracked changes (ODF 1.3 part 3, 5.5) -----------------------------------------

mod tracked {
    use typeset::{Block, Document, Paragraph, RevKind};

    fn lo(name: &str) -> (Document, super::super::Report) {
        let bytes: &[u8] = match name {
            "basic" => include_bytes!("../testdata/changes-basic.odt"),
            "format" => include_bytes!("../testdata/changes-format.odt"),
            "join" => include_bytes!("../testdata/changes-join.odt"),
            "whole" => include_bytes!("../testdata/changes-whole.odt"),
            "table" => include_bytes!("../testdata/changes-table.odt"),
            "recording" => include_bytes!("../testdata/changes-recording.odt"),
            _ => panic!("no such file"),
        };
        super::super::read(std::io::Cursor::new(bytes)).expect("an odt")
    }

    /// A paragraph as text with its changes marked: `{+Author:inserted+}`,
    /// `{-Author:deleted-}` (`(ins Author)` when the deleted text was inserted by
    /// another), `{~Author:reformatted~}`, and `¶+` or `¶-` after a paragraph end
    /// that was inserted or deleted
    pub fn marked(p: &Paragraph) -> String {
        let mut out = String::new();
        let mut at = 0usize;
        let mut spans = p.rev.deleted.iter().peekable();
        let put_spans = |out: &mut String, at: usize, spans: &mut std::iter::Peekable<std::slice::Iter<typeset::DelSpan>>| {
            while let Some(d) = spans.next_if(|d| d.off <= at) {
                let outer = d.outer.as_ref().map(|o| format!("(ins {})", o.author)).unwrap_or_default();
                out.push_str(&format!("{{-{}{}:{}-}}", outer, d.rev.author, d.text()));
            }
        };
        for r in &p.runs {
            // Cut the run where a deleted span stands inside it
            let mut rest = r.text.as_str();
            loop {
                put_spans(&mut out, at, &mut spans);
                let cut = spans.peek().map(|d| d.off - at).filter(|k| *k > 0 && *k < rest.len());
                let (piece, next) = match cut {
                    Some(k) => rest.split_at(k),
                    None => (rest, ""),
                };
                let (a, b) = match (&r.fmt.rev, &r.fmt.rpr_change) {
                    (Some(x), _) if x.kind == RevKind::Ins => (format!("{{+{}:", x.author), "+}".to_string()),
                    (_, Some(x)) => (format!("{{~{}:", x.author), "~}".to_string()),
                    _ => (String::new(), String::new()),
                };
                if !piece.is_empty() {
                    out.push_str(&a);
                    out.push_str(piece);
                    out.push_str(&b);
                }
                at += piece.len();
                if next.is_empty() {
                    break;
                }
                rest = next;
            }
        }
        put_spans(&mut out, usize::MAX, &mut spans);
        for m in &p.rev.mark {
            out.push_str(if m.kind == RevKind::Ins { "¶+" } else { "¶-" });
        }
        out
    }

    /// Every paragraph of the body and of the cells, marked
    fn all(d: &Document) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for b in &d.blocks {
            match b {
                Block::Para(p) => out.push(marked(p)),
                Block::Table(t) => {
                    for row in &t.rows {
                        for c in row {
                            out.extend(c.paragraphs.iter().map(marked));
                        }
                    }
                }
            }
        }
        out
    }

    fn text(d: &Document) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for b in &d.blocks {
            if let Block::Para(p) = b {
                out.push(p.runs.iter().map(|r| r.text.as_str()).collect());
            }
        }
        out
    }

    fn accepted(mut d: Document) -> (Vec<String>, typeset::Resolved) {
        let r = d.resolve_changes(typeset::RevAction::Accept, &typeset::RevScope::All, None);
        (text(&d), r)
    }

    fn rejected(mut d: Document) -> (Vec<String>, typeset::Resolved) {
        let r = d.resolve_changes(typeset::RevAction::Reject, &typeset::RevScope::All, None);
        (text(&d), r)
    }

    #[test]
    fn insertions_and_deletions_of_two_authors() {
        let (d, rep) = lo("basic");
        assert!(d.tracked_changes);
        assert!(rep.record_changes, "no text:track-changes attribute means recording is on");
        assert!(rep.notes.is_empty(), "{:?}", rep.notes);
        assert_eq!(
            all(&d),
            [
                "The {-Aki Ito:quick -}brown{+Bo Kato: and red+} fox {-Bo Kato:jumps o-}ver the {-(ins Aki Ito)Bo Kato:very -}lazy dog.",
                "A second paragraph stays as it is.",
            ]
        );
        // The text of the model is the text with every change accepted
        assert_eq!(text(&d)[0], "The brown and red fox ver the lazy dog.");
        // The authors take their colours in the order the engine counts them (the runs of a
        // paragraph before its deleted text)
        assert_eq!(d.rev_authors(), ["Bo Kato", "Aki Ito"]);
        let list = d.tracked_changes();
        let kinds: Vec<&str> = list.iter().map(|c| c.kind.name()).collect();
        assert_eq!(kinds, ["deletion", "insertion", "deletion", "deletion"]);
        // The date is the one of office:change-info
        assert!(list[0].date.as_deref().is_some_and(|s| s.starts_with("20") && s.contains('T')));
    }

    #[test]
    fn accepting_and_rejecting_everything() {
        let (a, ra) = accepted(lo("basic").0);
        assert_eq!(a[0], "The brown and red fox ver the lazy dog.");
        assert_eq!((ra.done, ra.skipped), (4, 0));
        // Rejecting: the deletions are back; the insertion of Bo goes, and so does the
        // one of Aki that Bo had deleted (the deletion comes back as the insertion
        // and the insertion is rejected too)
        let (r, rr) = rejected(lo("basic").0);
        assert_eq!(r[0], "The quick brown fox jumps over the lazy dog.");
        assert_eq!(rr.skipped, 0);
    }

    #[test]
    fn a_deletion_over_paragraph_ends_cuts_the_paragraph() {
        let (d, _) = lo("join");
        assert_eq!(
            all(&d),
            [
                "First paragraph {-Aki Ito:ends here.-}¶-",
                "{-Aki Ito:Second paragraph -}starts here.",
                "Third one.¶+",
                "{+Bo Kato:An inserted paragraph.+}",
            ]
        );
        // Accepted: the paragraphs are joined, and the inserted paragraph stays
        let (a, _) = accepted(lo("join").0);
        assert_eq!(a, ["First paragraph starts here.", "Third one.", "An inserted paragraph."]);
        // Rejected: two paragraphs again, and the inserted paragraph is gone
        let (r, _) = rejected(lo("join").0);
        assert_eq!(r, ["First paragraph ends here.", "Second paragraph starts here.", "Third one."]);
    }

    #[test]
    fn deletions_at_the_borders_of_paragraphs() {
        let (d, _) = lo("whole");
        assert_eq!(
            all(&d),
            [
                "Alpha one.",
                "{-Aki Ito:Beta two.-}¶-",
                "Gamma three.",
                "Delta {-Aki Ito:four.-}",
                "Epsilon five.¶-",
                "Zeta six.",
            ]
        );
        let (a, _) = accepted(lo("whole").0);
        assert_eq!(a, ["Alpha one.", "Gamma three.", "Delta ", "Epsilon five.Zeta six."]);
        let (r, _) = rejected(lo("whole").0);
        assert_eq!(r, ["Alpha one.", "Beta two.", "Gamma three.", "Delta four.", "Epsilon five.", "Zeta six."]);
    }

    #[test]
    fn a_format_change_can_be_accepted_and_not_rejected() {
        let (d, rep) = lo("format");
        assert_eq!(all(&d)[0], "Make this word {~Aki Ito:bold~}, and this paragraph centred.");
        assert!(rep.notes.iter().any(|n| n.contains("format change")), "{:?}", rep.notes);
        let list = d.tracked_changes();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind.name(), "text_format");
        // Accepting drops the record; rejecting cannot, an odt keeps no old properties
        let mut a = lo("format").0;
        let r = a.resolve_changes(typeset::RevAction::Accept, &typeset::RevScope::All, None);
        assert_eq!((r.done, r.skipped), (1, 0));
        assert!(a.tracked_changes().is_empty());
        let mut j = lo("format").0;
        let r = j.resolve_changes(typeset::RevAction::Reject, &typeset::RevScope::All, None);
        assert_eq!((r.done, r.skipped), (0, 1));
        assert_eq!(j.tracked_changes().len(), 1);
    }

    #[test]
    fn changes_in_the_cells_of_a_table() {
        let (d, _) = lo("table");
        assert!(all(&d).iter().any(|s| s == "{+Aki Ito:new+}"), "{:?}", all(&d));
        let list = d.tracked_changes();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].place.cell.map(|c| c.2), Some(0));
    }

    #[test]
    fn recording_on_without_changes() {
        let (d, rep) = lo("recording");
        assert!(rep.record_changes);
        assert!(!d.tracked_changes);
        assert!(d.tracked_changes().is_empty());
    }

    #[test]
    fn recording_is_off_without_the_element_or_with_false() {
        let (_, rep) = super::doc_report("<text:p>x</text:p>");
        assert!(!rep.record_changes);
        let (d, rep) = super::doc_report(
            r#"<text:tracked-changes text:track-changes="false"><text:changed-region text:id="a"><text:insertion><office:change-info><dc:creator>Z</dc:creator><dc:date>2026-01-02T03:04:05</dc:date></office:change-info></text:insertion></text:changed-region></text:tracked-changes><text:p>x<text:change-start text:change-id="a"/>y<text:change-end text:change-id="a"/></text:p>"#,
        );
        assert!(!rep.record_changes);
        assert!(d.tracked_changes);
    }

    #[test]
    fn markers_between_blocks_insert_whole_paragraphs() {
        let (d, _) = super::doc_report(
            r#"<text:tracked-changes><text:changed-region text:id="a"><text:insertion><office:change-info><dc:creator>Z</dc:creator><dc:date>2026-01-02T03:04:05</dc:date></office:change-info></text:insertion></text:changed-region></text:tracked-changes><text:p>before</text:p><text:change-start text:change-id="a"/><text:p>one</text:p><text:p>two</text:p><text:change-end text:change-id="a"/><text:p>after</text:p>"#,
        );
        assert_eq!(all(&d), ["before", "{+Z:one+}¶+", "{+Z:two+}¶+", "after"]);
        let (r, _) = rejected(d);
        assert_eq!(text_of(&r), "before\nafter");
    }

    fn text_of(v: &[String]) -> String {
        v.join("\n")
    }

    #[test]
    fn a_deletion_whose_last_paragraph_is_not_merged() {
        let (d, _) = super::doc_report(
            r#"<text:tracked-changes><text:changed-region text:id="a" text:merge-last-paragraph="false"><text:deletion><office:change-info><dc:creator>Z</dc:creator><dc:date>2026-01-02T03:04:05</dc:date></office:change-info><text:p>gone one</text:p><text:p>gone two</text:p></text:deletion></text:changed-region></text:tracked-changes><text:p>keep<text:change text:change-id="a"/>more</text:p>"#,
        );
        assert_eq!(all(&d), ["keep{-Z:gone one-}¶-", "{-Z:gone two-}¶-", "more"]);
        let (a, _) = accepted(d);
        assert_eq!(a, ["keepmore"]);
    }

    #[test]
    fn the_changes_are_shown_as_in_a_docx() {
        let (d, _) = lo("basic");
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let shown = p.display_runs().expect("a paragraph with changes is drawn specially");
        let struck: Vec<&str> = shown.iter().filter(|(r, _)| r.fmt.strike).map(|(r, _)| r.text.as_str()).collect();
        assert_eq!(struck, ["quick ", "jumps o", "very "]);
        let underlined: Vec<&str> = shown.iter().filter(|(r, _)| r.fmt.underline).map(|(r, _)| r.text.as_str()).collect();
        assert_eq!(underlined, [" and red"]);
        // One colour for each author, as the engine numbers them
        let colour = |t: &str| shown.iter().find(|(r, _)| r.text == t).and_then(|(r, _)| r.fmt.color.clone());
        assert_eq!(colour(" and red"), Some(typeset::REV_PALETTE[0].to_string()));
        assert_eq!(colour("quick "), Some(typeset::REV_PALETTE[1].to_string()));
        assert_eq!(colour("jumps o"), Some(typeset::REV_PALETTE[0].to_string()));
    }

    /// Saving an odt writes a docx; the changes must come through it
    #[test]
    fn the_changes_survive_saving_as_a_docx() {
        for name in ["basic", "join", "whole", "table"] {
            let (d, _) = lo(name);
            let before = all(&d);
            let mut out = std::io::Cursor::new(Vec::new());
            ooxml::write(&d, &mut out).expect("written");
            let (back, _) = ooxml::read(std::io::Cursor::new(out.into_inner())).expect("read back");
            assert!(back.tracked_changes, "{name}");
            assert_eq!(all(&back), before, "{name}");
        }
    }

    #[test]
    fn a_format_change_is_not_written_to_a_docx() {
        let (d, _) = lo("format");
        let mut out = std::io::Cursor::new(Vec::new());
        ooxml::write(&d, &mut out).expect("written");
        let bytes = out.into_inner();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        // CT_RPrChange needs the old properties, which an odt has not
        assert!(!xml.contains("rPrChange"));
        assert!(xml.contains("bold"));
    }
}

#[test]
fn style_drop_cap_is_read_and_written_back() {
    let content = r##"<office:document-content><office:automatic-styles><style:style style:name="D" style:family="paragraph"><style:paragraph-properties><style:drop-cap style:lines="3" style:length="2" style:distance="1.5mm"/></style:paragraph-properties></style:style><style:style style:name="N" style:family="paragraph"><style:paragraph-properties><style:drop-cap style:lines="1" style:length="1" style:distance="0mm"/></style:paragraph-properties></style:style></office:automatic-styles><office:body><office:text><text:p text:style-name="D">Of all the words</text:p><text:p text:style-name="N">plain</text:p></office:text></office:body></office:document-content>"##;
    let d = super::parse(content, "<office:document-styles/>", "").0;
    let ps: Vec<_> = d.paragraphs().collect();
    assert!(ps[0].dropcap);
    assert_eq!(ps[0].dropcap_odf, Some(typeset::DropCapOdf { lines: 3, length: 2, distance_mm: 1.5, style: None }));
    // A style of one line has no drop cap
    assert!(!ps[1].dropcap && ps[1].dropcap_odf.is_none());
}

#[test]
fn a_gradient_fill_and_its_opacity_become_a_gradfill() {
    let styles = r##"<office:document-styles><office:styles><draw:gradient draw:name="G1" draw:style="linear" draw:start-color="#ff0000" draw:end-color="#0000ff" draw:start-intensity="100%" draw:end-intensity="100%" draw:angle="45deg" draw:border="0%"/><draw:gradient draw:name="G2" draw:style="axial" draw:start-color="#ff0000" draw:end-color="#0000ff" draw:start-intensity="100%" draw:end-intensity="100%" draw:angle="0deg" draw:border="0%"/><draw:gradient draw:name="G3" draw:style="radial" draw:cx="50%" draw:cy="50%" draw:start-color="#ff0000" draw:end-color="#0000ff" draw:start-intensity="100%" draw:end-intensity="100%" draw:border="0%"/><draw:opacity draw:name="O1" draw:style="linear" draw:start="100%" draw:end="0%" draw:angle="45deg" draw:border="0%"/></office:styles></office:document-styles>"##;
    let shape = |style: &str| format!(r##"<draw:custom-shape text:anchor-type="paragraph" draw:style-name="{style}" svg:x="0mm" svg:y="0mm" svg:width="40mm" svg:height="30mm"><draw:enhanced-geometry svg:viewBox="0 0 21600 21600" draw:type="rectangle"/></draw:custom-shape>"##);
    let content = format!(
        r##"<office:document-content><office:automatic-styles><style:style style:name="a" style:family="graphic"><style:graphic-properties draw:fill="gradient" draw:fill-gradient-name="G1" draw:opacity-name="O1"/></style:style><style:style style:name="b" style:family="graphic"><style:graphic-properties draw:fill="gradient" draw:fill-gradient-name="G2"/></style:style><style:style style:name="c" style:family="graphic"><style:graphic-properties draw:fill="gradient" draw:fill-gradient-name="G3"/></style:style><style:style style:name="d" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#336699" draw:opacity-name="O1"/></style:style></office:automatic-styles><office:body><office:text><text:p>x{}{}{}{}</text:p></office:text></office:body></office:document-content>"##,
        shape("a"), shape("b"), shape("c"), shape("d")
    );
    let d = super::parse(&content, styles, "").0;
    let anchors: Vec<&String> = d.paragraphs().flat_map(|p| p.anchors.iter()).collect();
    assert_eq!(anchors.len(), 4);
    // Linear, 45 degrees counter-clockwise: 90 - 45 = 45 degrees clockwise (2 700 000), and the
    // second stop is transparent
    assert!(anchors[0].contains(r#"<a:lin ang="2700000""#) && anchors[0].contains(r#"<a:alpha val="0"/>"#), "{}", anchors[0]);
    assert!(anchors[0].contains(r#"<a:gs pos="0"><a:srgbClr val="FF0000"/>"#) && anchors[0].contains(r#"<a:gs pos="100000"><a:srgbClr val="0000FF">"#), "{}", anchors[0]);
    // Axial: the start colour in the middle, the end colour at both edges
    assert!(anchors[1].contains(r#"<a:gs pos="0"><a:srgbClr val="0000FF"/>"#) && anchors[1].contains(r#"<a:gs pos="50000"><a:srgbClr val="FF0000"/>"#) && anchors[1].contains(r#"<a:gs pos="100000"><a:srgbClr val="0000FF"/>"#), "{}", anchors[1]);
    // Radial: the start colour on the outside, which is the last stop of DrawingML's circle
    assert!(anchors[2].contains(r#"<a:path path="circle" odf="radial">"#) && anchors[2].contains(r#"<a:gs pos="0"><a:srgbClr val="0000FF"/>"#) && anchors[2].contains(r#"<a:gs pos="100000"><a:srgbClr val="FF0000"/>"#), "{}", anchors[2]);
    // A solid colour with a transparency gradient fades the one colour
    assert!(anchors[3].contains(r#"val="336699""#) && anchors[3].contains(r#"<a:alpha val="0"/>"#) && anchors[3].contains("<a:gradFill"), "{}", anchors[3]);
}

/// An odt with three master pages: the first has a header, a footer, a first-page header and a
/// left (even) header; the second has no header; the third has a header of its own
const THREE_MASTERS_STYLES: &str = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="1cm" fo:margin-bottom="1cm" fo:margin-left="2cm" fo:margin-right="2cm"><style:header-style><style:header-footer-properties fo:min-height="0.8cm"/></style:header-style><style:footer-style><style:header-footer-properties fo:min-height="0.8cm"/></style:footer-style></style:page-layout-properties></style:page-layout><style:page-layout style:name="pm2"><style:page-layout-properties fo:page-width="29.7cm" fo:page-height="21cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>H-odd</text:p></style:header><style:header-left><text:p>H-even</text:p></style:header-left><style:header-first><text:p>H-first</text:p></style:header-first><style:footer><text:p>F-one</text:p></style:footer></style:master-page><style:master-page style:name="M2" style:page-layout-name="pm2"></style:master-page><style:master-page style:name="M3" style:page-layout-name="pm1"><style:header><text:p>H-three</text:p></style:header></style:master-page></office:master-styles></office:document-styles>"##;

const THREE_MASTERS_CONTENT: &str = r##"<office:document-content><office:automatic-styles><style:style style:name="P2" style:family="paragraph" style:master-page-name="M2"/><style:style style:name="P3" style:family="paragraph" style:master-page-name="M3"/></office:automatic-styles><office:body><office:text><text:p>one</text:p><text:p text:style-name="P2">two</text:p><text:p text:style-name="P3">three</text:p></office:text></office:body></office:document-content>"##;

/// The text of the header or footer parts of every section of a document: for each section the
/// default, first-page and even-page parts, as the pages show them
fn hf_summary(d: &typeset::Document) -> Vec<String> {
    let t = |h: &typeset::HeadFoot| typeset::paras_text(&h.paragraphs);
    let o = |h: &Option<typeset::HeadFoot>| h.as_ref().map(|h| typeset::paras_text(&h.paragraphs)).unwrap_or_default();
    // What the pages show: the first-page parts only with `title_pg`, the even-page parts
    // only when the odd and even pages differ (otherwise the even pages show the default parts)
    let one = |h: &typeset::HeadFoot, f: &typeset::HeadFoot, fh: &Option<typeset::HeadFoot>, ff: &Option<typeset::HeadFoot>,
               eh: &Option<typeset::HeadFoot>, ef: &Option<typeset::HeadFoot>, title_pg: bool, even_odd: bool| {
        let (fh, ff) = if title_pg { (o(fh), o(ff)) } else { Default::default() };
        let (eh, ef) = if even_odd { (o(eh), o(ef)) } else { (t(h), t(f)) };
        format!("{}|{}|{}|{}|{}|{}|{}", t(h), t(f), fh, ff, eh, ef, title_pg)
    };
    let mut v: Vec<String> = d
        .sect_hf
        .values()
        .map(|s| one(&s.header, &s.footer, &s.first_header, &s.first_footer, &s.even_header, &s.even_footer, s.title_pg, s.even_odd))
        .collect();
    v.push(one(&d.header, &d.footer, &d.first_header, &d.first_footer, &d.even_header, &d.even_footer, d.title_pg, d.even_odd));
    v
}

/// Saving an odt as a docx writes the parts of every section: the first-page and the even-page
/// headers and footers, `w:titlePg` and `w:evenAndOddHeaders`, and the paper of each section
#[test]
fn an_odt_saved_as_a_docx_keeps_the_header_parts_of_every_section() {
    let d = super::parse(THREE_MASTERS_CONTENT, THREE_MASTERS_STYLES, "").0;
    let before = hf_summary(&d);
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write(&d, &mut out).expect("written");
    let bytes = out.into_inner();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
    let mut read = |n: &str| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(n).unwrap(), &mut s).unwrap();
        s
    };
    let doc_xml = read("word/document.xml");
    assert!(doc_xml.contains("<w:titlePg/>"), "{doc_xml}");
    assert!(doc_xml.contains(r#"w:type="first""#) && doc_xml.contains(r#"w:type="even""#));
    assert_eq!(doc_xml.matches("<w:sectPr>").count(), 3, "one section properties for each section");
    assert!(read("word/settings.xml").contains("<w:evenAndOddHeaders/>"));
    let (back, _) = ooxml::read(std::io::Cursor::new(bytes)).expect("read back");
    assert_eq!(hf_summary(&back), before);
    // The paper of the second section is landscape
    let Block::Para(p) = &back.blocks[1] else { panic!("not a paragraph") };
    let page = p.sect.as_ref().expect("a section break").page;
    assert!(page.w_mm > page.h_mm, "{page:?}");
}

/// A section whose master page has no header does not inherit the header of the one before
#[test]
fn a_section_without_a_header_gets_an_empty_part_in_the_docx() {
    let d = super::parse(THREE_MASTERS_CONTENT, THREE_MASTERS_STYLES, "").0;
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write(&d, &mut out).expect("written");
    let (back, _) = ooxml::read(std::io::Cursor::new(out.into_inner())).expect("read back");
    let second = back.sect_hf.values().nth(1).expect("the second section");
    assert_eq!(typeset::paras_text(&second.header.paragraphs), "");
    assert_eq!(typeset::paras_text(&second.footer.paragraphs), "");
    assert!(!second.even_odd || typeset::paras_text(&second.even_header.as_ref().map_or(vec![], |h| h.paragraphs.clone())).is_empty());
}

/// The shapes of an odt saved as a docx are read back as shapes, at the place the odt gave them.
/// The odt's own attributes travel as escaped text inside `a:ext`; reading them as prefixes that
/// cannot be resolved dropped every shape when the docx was opened (2026-11-04).
#[test]
fn an_odt_with_shapes_saved_as_a_docx_reads_its_shapes_back() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join("gradient-fill.odt");
    let (d, _) = super::read(std::io::BufReader::new(std::fs::File::open(path).unwrap())).expect("odt");
    let anchors_of = |d: &typeset::Document| -> Vec<String> {
        d.blocks
            .iter()
            .filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None })
            .flat_map(|p| p.anchors.iter().cloned())
            .collect()
    };
    let places = |d: &typeset::Document| -> Vec<(String, i32, i32, i32, i32)> {
        anchors_of(d)
            .iter()
            .flat_map(|a| ooxml::foreign_shapes_in(a, &d.theme_colors, &d.theme_line_pt))
            .map(|f| (f.look.kind.clone(), f.x_mm.round() as i32, f.y_mm.round() as i32, f.w_mm.round() as i32, f.h_mm.round() as i32))
            .collect()
    };
    let before = places(&d);
    assert!(!before.is_empty(), "the odt has shapes");
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write(&d, &mut out).expect("written");
    let (back, _) = ooxml::read(std::io::Cursor::new(out.into_inner())).expect("read back");
    assert_eq!(places(&back), before);
}

fn odt_as_docx_zip(name: &str) -> (typeset::Document, zip::ZipArchive<std::io::Cursor<Vec<u8>>>) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name);
    let (d, _) = super::read(std::io::BufReader::new(std::fs::File::open(path).unwrap())).expect("odt");
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write(&d, &mut out).expect("written");
    (d, zip::ZipArchive::new(std::io::Cursor::new(out.into_inner())).unwrap())
}

fn zip_text(z: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>, name: &str) -> String {
    let mut s = String::new();
    std::io::Read::read_to_string(&mut z.by_name(name).unwrap_or_else(|_| panic!("no {name}")), &mut s).unwrap();
    s
}

/// The picture of an odt's header is a part of the docx: the drawing names a relationship of the
/// header part, which names the media file (2026-11-04: the drawing named a relationship that
/// did not exist and no picture was written)
#[test]
fn the_picture_of_an_odt_header_is_written_into_the_docx() {
    let (_, mut z) = odt_as_docx_zip("header-picture.odt");
    let hdr = zip_text(&mut z, "word/johdr1.xml");
    assert!(hdr.contains(r#"r:embed="rIdJO1""#), "{hdr}");
    let rels = zip_text(&mut z, "word/_rels/johdr1.xml.rels");
    assert!(rels.contains(r#"Id="rIdJO1""#) && rels.contains("media/johdr1_img1.jpeg"), "{rels}");
    assert!(z.by_name("word/media/johdr1_img1.jpeg").is_ok());
    assert!(zip_text(&mut z, "[Content_Types].xml").contains(r#"Extension="jpeg""#));
}

/// The table of an odt's header is written to the header part, and the section refers to it
#[test]
fn the_table_of_an_odt_header_is_written_into_the_docx() {
    let (_, mut z) = odt_as_docx_zip("header-table.odt");
    let hdr = zip_text(&mut z, "word/johdr1.xml");
    assert!(hdr.contains("<w:tbl>") && hdr.contains("<w:tc>"), "{hdr}");
    assert!(zip_text(&mut z, "word/document.xml").contains(r#"<w:headerReference w:type="default" r:id="rIdJOhdr"/>"#));
}

/// The pictures of an odt's body are written too: the floating one, and the one anchored as a
/// character, at its place in the text
#[test]
fn the_pictures_of_an_odt_body_are_written_into_the_docx() {
    let (d, _) = odt_as_docx_zip("header-picture.odt");
    let pictures = d.blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).map(|p| p.images.len()).sum::<usize>();
    assert_eq!(pictures, 0, "the picture is in the header only");
    // A picture in a paragraph of the body
    let mut d = d;
    let im = typeset::InlineImage {
        bytes: std::sync::Arc::new(vec![0x89, b'P', b'N', b'G', 0, 0, 0, 0]),
        w_mm: 10.0,
        h_mm: 5.0,
        shape: None,
        tex: None,
        src: None,
        off: 3,
        fill: None,
        parts: Vec::new(),
        valign: Default::default(),
    };
    let Block::Para(mut p) = typeset::Document::plain("abcdef").blocks.remove(0) else { panic!("a paragraph") };
    p.images.push(im);
    d.blocks.push(Block::Para(p));
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write(&d, &mut out).expect("written");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(out.into_inner())).unwrap();
    let body = zip_text(&mut z, "word/document.xml");
    let at = body.find("<wp:inline").expect("the picture is written in the line");
    assert!(body[..at].contains("abc") && body[at..].contains("def"), "the picture stands after the third character");
    assert!(z.by_name("word/media/joimg1.png").is_ok());
}

/// One sample of each picture format, as the first bytes show it
fn picture_samples() -> Vec<(&'static str, &'static str, Vec<u8>)> {
    let mut emf = vec![0u8; 88];
    emf[0] = 1;
    emf[40..44].copy_from_slice(b" EMF");
    let mut bmp = b"BM".to_vec();
    bmp.extend_from_slice(&[0x3A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x36, 0, 0, 0]);
    vec![
        ("png", "image/png", vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2]),
        ("jpeg", "image/jpeg", vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2]),
        ("gif", "image/gif", b"GIF89a\x01\x00\x01\x00".to_vec()),
        ("bmp", "image/bmp", bmp),
        ("tiff", "image/tiff", b"II*\x00\x08\x00\x00\x00".to_vec()),
        ("svg", "image/svg+xml", b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\"/>".to_vec()),
        ("emf", "image/x-emf", emf),
        ("wmf", "image/x-wmf", vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0, 0, 0, 1, 2]),
        ("webp", "image/webp", b"RIFF\x10\x00\x00\x00WEBPVP8 ".to_vec()),
    ]
}

fn picture_in_line(bytes: &[u8]) -> typeset::InlineImage {
    typeset::InlineImage {
        bytes: std::sync::Arc::new(bytes.to_vec()),
        w_mm: 10.0,
        h_mm: 5.0,
        shape: None,
        tex: None,
        src: None,
        off: 3,
        fill: None,
        parts: Vec::new(),
        valign: Default::default(),
    }
}

fn docx_zip_of(d: &typeset::Document) -> zip::ZipArchive<std::io::Cursor<Vec<u8>>> {
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write(d, &mut out).expect("written");
    zip::ZipArchive::new(std::io::Cursor::new(out.into_inner())).unwrap()
}

fn zip_bytes(z: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>, name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    std::io::Read::read_to_end(&mut z.by_name(name).unwrap_or_else(|_| panic!("no {name}")), &mut v).unwrap();
    v
}

/// What a docx must hold for a picture of `ext`: the part with the bytes, the declaration of its
/// content type, and the relationship that names the part. An SVG is two parts: the blank raster
/// that older readers draw and the SVG that `asvg:svgBlip` names
fn assert_docx_holds_picture(z: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>, part: &str, rels: &str, doc: &str, ext: &str, mime: &str, bytes: &[u8]) {
    let ct = zip_text(z, "[Content_Types].xml");
    assert!(ct.contains(&format!(r#"Extension="{ext}" ContentType="{mime}""#)), "{ext}: {ct}");
    let rel = zip_text(z, rels);
    let stem = part.rsplit('/').next().unwrap();
    if ext == "svg" {
        let png = format!("{}1.png", stem);
        let svg = format!("{}2.svg", stem);
        assert!(rel.contains(&format!("media/{png}")) && rel.contains(&format!("media/{svg}")), "{rel}");
        assert_eq!(zip_bytes(z, &format!("word/media/{svg}")), bytes);
        assert!(zip_bytes(z, &format!("word/media/{png}")).starts_with(b"\x89PNG"));
        let d = zip_text(z, doc);
        assert!(d.contains("asvg:svgBlip") && d.contains(r#"r:embed="rIdJO2""#) && d.contains(r#"r:embed="rIdJO1""#), "{d}");
    } else {
        let name = format!("{stem}1.{ext}");
        assert!(rel.contains(&format!(r#"Id="rIdJO1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{name}""#)), "{ext}: {rel}");
        assert_eq!(zip_bytes(z, &format!("word/media/{name}")), bytes, "{ext}");
    }
}

/// A picture of any format that a docx can hold is written with its own extension, content type
/// and relationship (before 2026-11-04 only png and jpeg were: the rest were `bin`, which Word
/// does not open), the picture of the line and the one anchored to a paragraph alike
#[test]
fn every_picture_format_is_written_into_the_docx() {
    for (ext, mime, bytes) in picture_samples() {
        let mut d = typeset::Document::plain("abcdef");
        let Block::Para(p) = &mut d.blocks[0] else { panic!("a paragraph") };
        p.images.push(picture_in_line(&bytes));
        let mut z = docx_zip_of(&d);
        assert_docx_holds_picture(&mut z, "word/media/joimg", "word/_rels/document.xml.rels", "word/document.xml", ext, mime, &bytes);
    }
}

#[test]
fn a_floating_picture_of_any_format_is_written_into_the_docx() {
    for (ext, mime, bytes) in picture_samples() {
        let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:draw="d" xmlns:svg="sv" xmlns:xlink="x"><office:body><office:text><text:p>abc<draw:frame text:anchor-type="paragraph" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="1cm"><draw:image xlink:href="Pictures/a.bin"/></draw:frame></text:p></office:text></office:body></office:document-content>"##;
        let mut media = std::collections::BTreeMap::new();
        media.insert("Pictures/a.bin".to_string(), std::sync::Arc::new(bytes.clone()));
        let (d, _) = super::parse_with(content, "<office:document-styles/>", "", "", media);
        let mut z = docx_zip_of(&d);
        assert_docx_holds_picture(&mut z, "word/media/joimg", "word/_rels/document.xml.rels", "word/document.xml", ext, mime, &bytes);
    }
}

#[test]
fn a_picture_of_a_header_of_any_format_is_written_into_the_docx() {
    for (ext, mime, bytes) in picture_samples() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join("header-picture.odt");
        let (mut d, _) = super::read(std::io::BufReader::new(std::fs::File::open(path).unwrap())).expect("odt");
        let arc = std::sync::Arc::new(bytes.clone());
        let mut changed = 0;
        let mut set = |p: &mut typeset::Paragraph| {
            for im in p.images.iter_mut() {
                // (the drawing names the picture by the bytes, so it is changed with them)
                im.bytes = arc.clone();
                changed += 1;
            }
        };
        d.header.paragraphs.iter_mut().for_each(&mut set);
        for b in d.header.blocks.iter_mut() {
            if let Block::Para(p) = b {
                set(p);
            }
        }
        assert!(changed > 0);
        let mut z = docx_zip_of(&d);
        assert_docx_holds_picture(&mut z, "word/media/johdr1_img", "word/_rels/johdr1.xml.rels", "word/johdr1.xml", ext, mime, &bytes);
    }
}

/// The pictures of a docx go into an odt with their own type in the manifest
#[test]
fn every_picture_format_is_written_into_the_odt() {
    for (ext, mime, bytes) in picture_samples() {
        let mut d = typeset::Document::plain("abcdef");
        let Block::Para(p) = &mut d.blocks[0] else { panic!("a paragraph") };
        p.images.push(picture_in_line(&bytes));
        let (out, _) = super::write_bytes(&d).expect("odt");
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(out)).unwrap();
        let manifest = zip_text_of(&mut z, "META-INF/manifest.xml");
        let want = if ext == "jpeg" { "jpg" } else { ext };
        let entry = manifest.split("<manifest:file-entry").find(|e| e.contains("Pictures/") && e.contains(&format!(".{want}\""))).unwrap_or_else(|| panic!("{ext}: {manifest}"));
        assert!(entry.contains(&format!(r#"manifest:media-type="{mime}""#)), "{ext}: {entry}");
        let name = entry.split("manifest:full-path=\"").nth(1).unwrap().split('"').next().unwrap();
        let mut got = Vec::new();
        std::io::Read::read_to_end(&mut z.by_name(name).unwrap(), &mut got).unwrap();
        assert_eq!(got, bytes, "{ext}");
    }
}

fn zip_text_of(z: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>, name: &str) -> String {
    zip_text(z, name)
}

/// A cell of a table in the text that holds a value shows the value in the format of its style,
/// and not its paragraph (`header-table.odt`: LibreOffice shows the date, the string value and the
/// number, and not "This text should not appear")
#[test]
fn a_table_cell_with_a_value_shows_the_value() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/header-table.odt");
    let (d, _) = super::read(std::io::BufReader::new(std::fs::File::open(path).unwrap())).expect("odt");
    let Some(Block::Table(t)) = d.blocks.first() else { panic!("a table") };
    let shown: Vec<String> = t.rows[0].iter().map(|c| typeset::paras_text(&c.paragraphs)).collect();
    // (the styles are fr-LU: the short date of the language, and a space between the thousands)
    assert_eq!(shown[1], "18/02/2012", "{shown:?}");
    assert_eq!(shown[2], "USD", "{shown:?}");
    assert_eq!(shown[5], "500\u{a0}000,00", "{shown:?}");
    assert!(!shown.iter().any(|s| s.contains("should not appear")), "{shown:?}");
}

/// The text of a table cell with a value is the value in the format of its style (also when the
/// paragraph of the file says something else: LibreOffice shows the value), with the alignment
/// and the character properties of the cell style where the paragraph and the run state none
#[test]
fn the_value_of_a_table_cell_takes_the_format_and_the_look_of_its_cell_style() {
    let styles = r##"<number:currency-style style:name="n1"><number:number number:min-integer-digits="1" number:grouping="true" number:decimal-places="0"/><number:text> </number:text><number:currency-symbol>€</number:currency-symbol></number:currency-style><style:style style:name="c1" style:family="table-cell" style:data-style-name="n1"><style:paragraph-properties fo:text-align="end"/><style:text-properties fo:font-size="12pt" fo:font-weight="bold"/></style:style>"##;
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:number="n"><office:automatic-styles>{styles}</office:automatic-styles><office:body><office:text><table:table table:name="T"><table:table-column/><table:table-row><table:table-cell table:style-name="c1" office:value-type="currency" office:value="2580"><text:p>2.580 €</text:p></table:table-cell></table:table-row></table:table></office:text></office:body></office:document-content>"##
    );
    let (d, _) = super::parse(&content, "<office:document-styles/>", "");
    let Some(Block::Table(t)) = d.blocks.first() else { panic!("a table") };
    let p = &t.rows[0][0].paragraphs[0];
    assert_eq!(typeset::paras_text(&t.rows[0][0].paragraphs), "2,580 €");
    assert_eq!(p.align, typeset::Align::Right);
    assert_eq!(p.runs[0].size_pt, Some(12.0));
    assert!(p.runs[0].fmt.bold);
}

/// A number style that names a language and a country writes the number with the separators of
/// that locale, and a date style that takes its format and order from the language is the short
/// date of the locale (read off LibreOffice 25.2)
#[test]
fn a_data_style_with_a_locale_shows_its_separators_and_date_order() {
    let locales = [("fr", "LU"), ("de", "DE"), ("ja", "JP"), ("en", "US")];
    let mut styles = String::new();
    let mut cells = String::new();
    for (i, (l, c)) in locales.iter().enumerate() {
        styles.push_str(&format!(
            r#"<number:number-style style:name="n{i}" number:language="{l}" number:country="{c}"><number:number number:min-integer-digits="1" number:grouping="true" number:decimal-places="2"/></number:number-style>"#
        ));
        styles.push_str(&format!(
            r#"<number:date-style style:name="d{i}" number:language="{l}" number:country="{c}" number:format-source="language" number:automatic-order="true"><number:day/><number:text>/</number:text><number:month/><number:text>/</number:text><number:year/></number:date-style>"#
        ));
        styles.push_str(&format!(
            r#"<number:date-style style:name="e{i}" number:language="{l}" number:country="{c}"><number:day number:style="long"/><number:text>/</number:text><number:month number:style="long"/><number:text>/</number:text><number:year number:style="long"/></number:date-style>"#
        ));
        for k in ["n", "d", "e"] {
            styles.push_str(&format!(r#"<style:style style:name="c{k}{i}" style:family="table-cell" style:data-style-name="{k}{i}"/>"#));
        }
        cells.push_str(&format!(
            r#"<table:table-cell table:style-name="cn{i}" office:value-type="float" office:value="1234567.891"><text:p/></table:table-cell><table:table-cell table:style-name="cd{i}" office:value-type="date" office:date-value="2012-02-18"><text:p/></table:table-cell><table:table-cell table:style-name="ce{i}" office:value-type="date" office:date-value="2012-02-18"><text:p/></table:table-cell>"#
        ));
    }
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:number="n"><office:automatic-styles>{styles}</office:automatic-styles><office:body><office:text><table:table table:name="T"><table:table-column table:number-columns-repeated="12"/><table:table-row>{cells}</table:table-row></table:table></office:text></office:body></office:document-content>"##
    );
    let (d, _) = super::parse_with(&content, "<office:document-styles/>", "", "", Default::default());
    let Some(Block::Table(t)) = d.blocks.first() else { panic!("a table") };
    let shown: Vec<String> = t.rows[0].iter().map(|c| typeset::paras_text(&c.paragraphs)).collect();
    // For each locale: the number, the short date of the language, a date with its own items
    let want = [
        ["1\u{a0}234\u{a0}567,89", "18/02/2012", "18/02/2012"],
        ["1.234.567,89", "18.02.12", "18/02/2012"],
        ["1,234,567.89", "12/2/18", "18/02/2012"],
        ["1,234,567.89", "2/18/12", "18/02/2012"],
    ];
    for (i, w) in want.iter().enumerate() {
        assert_eq!(&shown[i * 3..i * 3 + 3], w, "{:?}: {shown:?}", locales[i]);
    }
}

/// A formula cell of a table (`table:formula`) shows what the formula gives now and not the value
/// the file stored: LibreOffice works the formulas out again when it lays the document out
/// (`incorrectsum.odt` stores 0 € for what is 1,278 €). A box is named by its place in its row,
/// so the cell after a column span is `C2`; a division by zero and a box that is not there are
/// faulty
#[test]
fn a_formula_cell_of_a_table_shows_the_value_of_its_formula() {
    let styles = r##"<number:currency-style style:name="n1"><number:number number:min-integer-digits="1" number:grouping="true" number:decimal-places="0"/><number:text> </number:text><number:currency-symbol>€</number:currency-symbol></number:currency-style><style:style style:name="c1" style:family="table-cell" style:data-style-name="n1"/>"##;
    let n = |v: &str| format!(r#"<table:table-cell table:style-name="c1" office:value-type="currency" office:value="{v}"><text:p>{v}</text:p></table:table-cell>"#);
    let f = |f: &str| format!(r#"<table:table-cell table:style-name="c1" table:formula="ooow:{f}" office:value-type="currency" office:value="0"><text:p>0 €</text:p></table:table-cell>"#);
    let plain = |f: &str| format!(r#"<table:table-cell table:formula="ooow:{f}" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>"#);
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:number="n"><office:automatic-styles>{styles}</office:automatic-styles><office:body><office:text><table:table table:name="T"><table:table-column/><table:table-column/><table:table-column/><table:table-column/>
<table:table-row><table:table-cell office:value-type="string"><text:p>a</text:p></table:table-cell><table:table-cell table:number-columns-spanned="2" office:value-type="string"><text:p>b</text:p></table:table-cell><table:covered-table-cell/>{}</table:table-row>
<table:table-row>{}</table:table-row>
<table:table-row>{}{}{}{}</table:table-row>
</table:table></office:text></office:body></office:document-content>"##,
        n("2580"),
        n("-1302"),
        f("sum(&lt;C1&gt;|&lt;A2&gt;)"),
        plain("&lt;A2&gt; / 3"),
        plain("&lt;A1&gt;/0"),
        plain("&lt;D1&gt;"),
    );
    let (d, _) = super::parse(&content, "<office:document-styles/>", "");
    let Some(Block::Table(t)) = d.blocks.first() else { panic!("a table") };
    let shown = |r: usize, c: usize| typeset::paras_text(&t.rows[r][c].paragraphs);
    // the sum of the boxes C1 and A2 (2580 - 1302); C1 is the cell after the column span
    assert_eq!(shown(2, 0), "1,278 €");
    // no number format: at most two decimals
    assert_eq!(shown(2, 1), "-434");
    assert_eq!(shown(2, 2), "** Expression is faulty **");
    assert_eq!(shown(2, 3), "** Expression is faulty **");
}

/// A heading outside a list is numbered by `text:outline-style` unless its style says it has no
/// list style; the number is made from the levels (checked against LibreOffice 25.2: levels I, 1,
/// a with a suffix, display-levels, a start value, restarts and skipped levels)
#[test]
fn headings_take_their_numbers_from_the_outline_style() {
    let content = r##"<office:document-content><office:automatic-styles><style:style style:name="No" style:family="paragraph"><style:paragraph-properties/></style:style></office:automatic-styles><office:body><office:text><text:h text:outline-level="1">A</text:h><text:h text:outline-level="2">B</text:h><text:h text:outline-level="3">C</text:h><text:h text:outline-level="3">D</text:h><text:h text:outline-level="2">E</text:h><text:h text:outline-level="3">F</text:h></office:text></office:body></office:document-content>"##;
    let styles = r##"<office:document-styles><office:styles><text:outline-style style:name="Outline"><text:outline-level-style text:level="1" style:num-format="I" style:num-suffix=". "><style:list-level-properties/></text:outline-level-style><text:outline-level-style text:level="2" style:num-format="1" style:num-suffix=". "><style:list-level-properties/></text:outline-level-style><text:outline-level-style text:level="3" style:num-format="a" style:num-suffix=") " text:display-levels="1"><style:list-level-properties/></text:outline-level-style></text:outline-style></office:styles></office:document-styles>"##;
    let d = super::parse(content, styles, "").0;
    assert_eq!(d.outline_num.len(), 3);
    assert_eq!(d.outline_num[2].fmt, Some(typeset::ListNumFmt::LowerLetter));
    let paras: Vec<&typeset::Paragraph> = d.blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).collect();
    assert!(paras.iter().all(|p| p.outline_num));
    // The number of a level from the counts of the levels (the layout keeps the counts)
    let label = |counts: [u32; 10], lv| typeset::outline_label(&d.outline_num, &counts, lv).unwrap();
    assert_eq!(label([2, 0, 0, 0, 0, 0, 0, 0, 0, 0], 1), "II. ");
    assert_eq!(label([2, 1, 0, 0, 0, 0, 0, 0, 0, 0], 2), "1. ");
    assert_eq!(label([2, 1, 3, 0, 0, 0, 0, 0, 0, 0], 3), "c) ");
}

#[test]
fn an_outline_level_shows_the_levels_it_displays_and_its_start_value() {
    use typeset::{ListNumFmt, OutlineLevel};
    let level = |display_levels, start, fmt, suffix: &str| OutlineLevel { fmt: Some(fmt), suffix: suffix.into(), display_levels, start, ..Default::default() };
    let levels = vec![level(1, 1, ListNumFmt::Decimal, "."), level(2, 1, ListNumFmt::UpperLetter, "."), level(3, 5, ListNumFmt::LowerRoman, ")")];
    // Each displayed level in its own format, joined by a dot, with the suffix of the level
    assert_eq!(typeset::outline_label(&levels, &[2, 3, 4, 0, 0, 0, 0, 0, 0, 0], 3).as_deref(), Some("2.C.iv)"));
    // A level not used yet counts as its first (LibreOffice: a level 2 heading under no level 1
    // one shows 1.A.)
    assert_eq!(typeset::outline_label(&levels, &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0], 2).as_deref(), Some("1.A."));
    // A level with no format shows no number
    let mut none = levels.clone();
    none[0].fmt = None;
    assert_eq!(typeset::outline_label(&none, &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0], 1), None);
    // `loext:num-list-format` wins when the file has it
    none[1].format = Some("[%1%/%2%]".into());
    assert_eq!(typeset::outline_label(&none, &[1, 2, 0, 0, 0, 0, 0, 0, 0, 0], 2).as_deref(), Some("[1/B]"));
}

/// A paragraph of a table cell that names no style takes the text properties of the cell's style
/// over the default style's; one that names a style (Standard too) does not (checked against
/// LibreOffice 25.2: 20pt bold red in the cell, the paragraph of the style Standard stays 12pt)
#[test]
fn an_unstyled_paragraph_of_a_cell_takes_the_text_of_the_cell_style() {
    let d = doc(
        r#"<table:table><table:table-column/><table:table-row><table:table-cell table:style-name="Cz"><text:p>plain</text:p><text:p text:style-name="Standard">named</text:p></table:table-cell></table:table-row></table:table>"#,
        r##"<style:style style:name="Cz" style:family="table-cell"><style:text-properties fo:font-size="20pt" fo:font-weight="bold"/></style:style>"##,
    );
    let Block::Table(t) = &d.blocks[0] else { panic!("not a table") };
    let (plain, named) = (&t.rows[0][0].paragraphs[0], &t.rows[0][0].paragraphs[1]);
    assert_eq!(plain.runs[0].size_pt, Some(20.0));
    assert!(plain.runs[0].fmt.bold);
    assert_eq!(named.runs[0].size_pt, None);
    assert!(!named.runs[0].fmt.bold);
}

#[test]
fn a_face_given_by_its_family_stands_over_the_face_of_the_style() {
    let auto = r#"<style:style style:name="T1" style:family="text"><style:text-properties fo:font-family="'BIZ UDGothic'" style:font-family-generic="swiss" style:font-family-asian="'BIZ UDMincho'"/></style:style>"#;
    let d = doc(r#"<text:p>a<text:span text:style-name="T1">b</text:span><text:span text:style-name="T1">漢</text:span></text:p>"#, auto);
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!() };
    let faces: Vec<_> = p.runs.iter().map(|r| (r.text.as_str(), r.font.as_deref().unwrap_or_default())).collect();
    assert_eq!(faces, [("a", ""), ("b", "BIZ UDGothic"), ("漢", "BIZ UDMincho")]);
}

#[test]
fn a_mirrored_preset_shape_of_an_odt_is_mirrored() {
    let shape = |mirror: &str| {
        format!(
            r#"<text:p><draw:custom-shape text:anchor-type="paragraph" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="1cm"><draw:enhanced-geometry {mirror} svg:viewBox="0 0 0 0" draw:type="ooxml-straightConnector1" draw:enhanced-path="M 0 0 L ?f0 ?f1 F N"><draw:equation draw:name="f0" draw:formula="logwidth"/><draw:equation draw:name="f1" draw:formula="logheight"/></draw:enhanced-geometry></draw:custom-shape></text:p>"#
        )
    };
    let body = format!("{}{}", shape(r#"draw:mirror-horizontal="false" draw:mirror-vertical="true""#), shape(r#"draw:mirror-horizontal="true""#));
    let d = doc(&body, "");
    let a: Vec<&String> = d.paragraphs().filter_map(|p| p.anchors.first()).collect();
    assert!(a[0].contains(r#"<a:xfrm flipV="1">"#) && a[1].contains(r#"<a:xfrm flipH="1">"#), "{a:?}");
}

#[test]
fn a_whole_document_nested_too_deep_converts() {
    std::thread::Builder::new().stack_size(8 << 20).spawn(|| {
        const N: usize = 100_000;
        let nested = |open: &str, close: &str, n: usize| format!("{}x{}", open.repeat(n), close.repeat(n));
        for body in [
            nested("<text:list><text:list-item>", "</text:list-item></text:list>", N / 2),
            nested("<text:p><text:span>", "</text:span></text:p>", N / 2),
            nested("<table:table><table:table-row><table:table-cell>", "</table:table-cell></table:table-row></table:table>", N / 3),
            nested("<draw:frame><draw:text-box>", "</draw:text-box></draw:frame>", N / 2),
        ] {
            let content = format!(
                r#"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:table="b" xmlns:draw="d"><office:body><office:text>{body}</office:text></office:body></office:document-content>"#
            );
            let (doc, _) = super::parse(&content, "", "");
            drop(doc);
        }
    }).unwrap().join().unwrap();
}

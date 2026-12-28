//! Tests of the right panel, the dialogs of advanced settings and the context menus
//! (src/rpanel.rs, src/dialogs.rs, src/ctxmenu.rs).

use crate::*;

fn with_text(this: &mut Writer, text: &str) {
    this.doc = typeset::Document::plain(text);
    this.ed = Editor::new(&this.doc.body_text());
    this.relayout();
}

fn para0(this: &Writer) -> typeset::Paragraph {
    this.doc.paragraphs().next().cloned().expect("a paragraph")
}

#[gpui::test]
fn the_number_fields_of_the_paragraph_panel_write_the_paragraph(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_text(this, "One paragraph");
        // 1 cm after the paragraph, 2 cm on the left, a hanging indent of 0.5 cm
        this.rp_apply("p-sa", 1.0);
        this.rp_apply("p-il", 2.0);
        this.rp_pick("p-sp", 2);
        this.rp_apply("p-isp", 0.5);
        let p = para0(this);
        assert!((p.space_after_pt - 28.346).abs() < 0.1, "space after {}", p.space_after_pt);
        assert!(p.after_explicit, "the paragraph must state its spacing");
        assert_eq!(p.left_twips, 1134);
        assert!(p.first_line_twips < 0, "hanging is a negative first line");
        assert_eq!(this.rp_value_text("p-il"), "2 センチ".replace("センチ", ui::t!("rp_cm")));
        // At least 0.5 cm for the lines
        this.rp_pick("p-lt", 1);
        this.rp_apply("p-ls", 0.7);
        let p = para0(this);
        let (pt, exact) = p.line_pt.expect("a line height");
        assert!(!exact);
        assert!((pt - 19.84).abs() < 0.1, "{pt}");
        // Back to a multiple
        this.rp_pick("p-lt", 0);
        this.rp_apply("p-ls", 1.5);
        let p = para0(this);
        assert!(p.line_pt.is_none());
        assert!((p.line_spacing - 1.5).abs() < 0.001);
        // The check box
        this.rp_toggle("p-same");
        assert_eq!(para0(this).contextual_spacing, Some(true));
        this.rp_set_colour("p-bg", Some(0xFFFF00));
        assert_eq!(para0(this).shade.as_deref(), Some("FFFF00"));
        this.rp_set_colour("p-bg", None);
        assert!(para0(this).shade.is_none());
    });
}

#[gpui::test]
fn a_typed_number_goes_in_when_enter_takes_it(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_text(this, "Typed");
        this.rp_begin("p-sb");
        assert!(this.rp_field.is_some());
        this.rp_ed = Editor::new("0.5 cm");
        this.rp_commit();
        assert!(this.rp_field.is_none());
        assert!((para0(this).space_before_pt - 14.17).abs() < 0.1);
        // Text that is not a number is dropped
        this.rp_begin("p-sb");
        this.rp_ed = Editor::new("abc");
        this.rp_commit();
        assert!((para0(this).space_before_pt - 14.17).abs() < 0.1);
    });
}

#[gpui::test]
fn the_table_panel_follows_the_cursor_and_writes_the_table(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.run_cmd("instable-go", cx);
        // The caret is in the first cell of the new table
        assert_eq!(this.rp_kind_auto(), crate::rpanel::RpKind::Table);
        this.switch_target(Target::Body);
        assert_eq!(this.rp_kind_auto(), crate::rpanel::RpKind::Paragraph);
        this.switch_target(Target::Cell { table: 0, row: 1, col: 1 });
        assert_eq!(this.rp_kind_auto(), crate::rpanel::RpKind::Table);
        assert!(this.rp_available(crate::rpanel::RpKind::Table));
        assert!(!this.rp_available(crate::rpanel::RpKind::Image));
        // The check boxes of Euro-Office's table panel
        this.rp_toggle("t-header");
        assert_eq!(this.doc.tables().next().unwrap().look.first_row, this.rp_checked("t-header"));
        let was = this.rp_checked("t-last");
        this.rp_toggle("t-last");
        assert_eq!(this.rp_checked("t-last"), !was);
        this.rp_toggle("t-repeat");
        assert!(this.doc.tables().next().unwrap().header_row);
        // The size of the row and the column
        this.rp_apply("t-h", 1.5);
        assert!((this.doc.tables().next().unwrap().row_mm[1] - 15.0).abs() < 0.01);
        this.rp_apply("t-w", 3.0);
        assert!((this.doc.tables().next().unwrap().col_mm[1] - 30.0).abs() < 0.01);
        this.rp_press("t-dist-cols");
        let t = this.doc.tables().next().unwrap();
        assert!(t.col_mm.windows(2).all(|c| (c[0] - c[1]).abs() < 0.01), "columns are not equal: {:?}", t.col_mm);
        // The border buttons set the edges of the cell
        this.rp_press("t-b-none");
        assert_eq!(this.rp_cell_edges(), [false; 4]);
        this.rp_press("t-b-left");
        assert_eq!(this.rp_cell_edges(), [false, true, false, false]);
        this.rp_press("t-b-all");
        assert_eq!(this.rp_cell_edges(), [true; 4]);
        // The cell's fill
        this.rp_set_colour("t-bg", Some(0xC6D9F0));
        assert_eq!(this.doc.tables().next().unwrap().rows[1][1].shade.as_deref(), Some("C6D9F0"));
        // Rows and columns from the menu of the panel
        this.rp_press("t-row-below");
        assert_eq!(this.doc.tables().next().unwrap().rows.len(), 4);
        this.rp_press("t-del-table");
        assert!(this.doc.tables().next().is_none());
        assert!(this.cursor_table().is_none());
    });
}

#[gpui::test]
fn the_paragraph_dialog_writes_every_tab(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_text(this, "Dialog");
        this.dlg_open_para();
        assert!(this.dlg.is_some());
        this.rp_pick("d-align", 3);
        this.rp_apply("d-il", 1.0);
        this.rp_toggle("d-pbb");
        this.rp_toggle("d-keeplines");
        this.rp_toggle("d-keepnext");
        this.rp_toggle("d-bt");
        this.rp_toggle("d-bb");
        this.rp_pick("d-bw", 3);
        this.rp_set_colour("d-fill", Some(0xFFF2CC));
        this.rp_toggle("d-strike");
        this.rp_apply("d-cs", 1.0);
        this.rp_apply("d-tabpos", 5.0);
        this.dlg_tab_action("tab-add");
        this.rp_pick("d-tabal", 2);
        this.rp_apply("d-tabpos", 8.0);
        this.dlg_tab_action("tab-add");
        this.dlg_ok();
        assert!(this.dlg.is_none());
        let p = para0(this);
        assert_eq!(p.align, Align::Justify);
        assert!(p.align_explicit);
        assert_eq!(p.left_twips, 567);
        assert!(p.page_break_before);
        assert_eq!(p.keep_lines, Some(true));
        assert_eq!(p.keep_next, Some(true));
        assert!(p.border.top && p.border.bottom && !p.border.left);
        assert!((p.border.w_pt - 1.5).abs() < 0.001);
        assert_eq!(p.shade.as_deref(), Some("FFF2CC"));
        assert!(p.runs[0].fmt.strike);
        assert!((p.runs[0].fmt.spacing_pt - 1.0).abs() < 0.001);
        assert_eq!(p.tab_stops.len(), 2);
        assert_eq!(p.tab_stops[1].kind, typeset::TabKind::Right);
        assert!(p.tabs_explicit);
        // Open again: the values come back
        this.dlg_open_para();
        assert!(this.dlg_checked("d-pbb"));
        assert!((this.dlg_num("d-il") - 1.0).abs() < 0.01);
        assert_eq!(this.dlg.as_ref().unwrap().tabs.len(), 2);
        // Cancel changes nothing
        this.rp_toggle("d-pbb");
        this.dlg_close();
        assert!(para0(this).page_break_before);
    });
}

#[gpui::test]
fn the_hyperlink_dialog_links_the_text(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_text(this, "See here");
        this.ed.move_to(4, false);
        this.ed.move_to(8, true);
        this.dlg_open_link();
        // The address box has the focus when the window opens
        assert_eq!(this.rp_field, Some("s-url"));
        this.rp_commit();
        assert_eq!(this.dlg_text_value("s-disp"), "here");
        this.dlg_set_text("s-url", "https://example.com/".into());
        this.dlg_set_text("s-tip", "Example".into());
        this.dlg_ok();
        let p = para0(this);
        let linked: Vec<_> = p.runs.iter().filter(|r| r.fmt.link.is_some()).collect();
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].text, "here");
        assert_eq!(linked[0].fmt.link.as_deref(), Some("https://example.com/"));
        assert_eq!(linked[0].fmt.link_attrs.as_ref().and_then(|a| a.tooltip.as_deref()), Some("Example"));
        // Nothing is made from a dialog with no address
        this.dlg_open_link();
        this.dlg_set_text("s-url", String::new());
        this.dlg_ok();
    });
}

#[gpui::test]
fn start_new_list_and_continue_numbering(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_text(this, "a\nb\nc\nd");
        let mut n = 0;
        for b in this.doc.blocks.iter_mut() {
            if let typeset::Block::Para(p) = b {
                p.list = ListKind::Number;
                p.list_id = Some(1);
                n += 1;
            }
        }
        assert_eq!(n, 4);
        // The cursor in the third paragraph: it and the one after it start a list of their own
        this.ed.move_to(4, false);
        let (pi, _) = this.cursor_para();
        assert_eq!(pi, 2);
        this.list_restart();
        let ids: Vec<_> = this.doc.paragraphs().map(|p| p.list_id).collect();
        assert_eq!(ids[0], Some(1));
        assert_eq!(ids[1], Some(1));
        assert_ne!(ids[2], Some(1));
        assert_eq!(ids[2], ids[3]);
        // Continue numbering: it joins the list above again
        this.list_continue();
        let ids: Vec<_> = this.doc.paragraphs().map(|p| p.list_id).collect();
        assert_eq!(ids, vec![Some(1); 4]);
        // A multilevel preset of the gallery stays the same preset when it starts again
        let preset = typeset::presets_of(typeset::PresetKind::Multi).next().unwrap();
        for p in this.doc.paragraphs_mut() {
            p.list_id = Some(typeset::preset_list_id(preset.id, 1));
        }
        this.list_restart();
        let of = |k: usize| typeset::preset_of_list_id(this.doc.paragraphs().nth(k).unwrap().list_id.unwrap()).map(|(p, i)| (p.id, i));
        assert_eq!((of(1), of(2), of(3)), (Some((preset.id, 1)), Some((preset.id, 2)), Some((preset.id, 2))));
    });
}

#[gpui::test]
fn the_context_menu_follows_what_is_under_the_pointer(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_text(this, "Menu");
        this.menu_at = Some((100.0, 200.0));
        let ids = |this: &Writer| this.menu_items().iter().map(|m| m.id).collect::<Vec<_>>();
        let text = ids(this);
        assert_eq!(&text[..4], &["cut", "copy", "paste", "f-print-sel"]);
        assert!(text.contains(&"para-adv") && text.contains(&"link") && text.contains(&"comment"));
        // The items of Euro-Office's paragraph group are in this order, between separators
        let at = |id: &str| text.iter().position(|m| *m == id).unwrap();
        assert!(at("page-break-before") < at("keep-lines") && at("keep-lines") < at("para-adv") && at("para-adv") < at("comment"));
        // In a table cell
        this.run_cmd("instable-go", cx);
        this.menu_at = Some((100.0, 200.0));
        this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
        let t = ids(this);
        for id in ["t-insert", "t-delete", "cell-merge", "cell-split", "t-dist-rows", "cell-align", "cell-dir", "table-caption", "table-adv", "para-adv"] {
            assert!(t.contains(&id), "the table menu has no {id}");
        }
        // One cell cannot be merged; split it into columns and rows: the grid grows and the
        // other cells of the row are merged down
        assert!(!this.cell_can_merge());
        assert!(this.cell_can_split());
        let cols0 = this.doc.tables().next().unwrap().rows[0].len();
        let rows0 = this.doc.tables().next().unwrap().rows.len();
        this.cell_split_to(2, 2);
        let t = this.doc.tables().next().unwrap();
        assert_eq!(t.rows.len(), rows0 + 1);
        assert_eq!(t.rows[0].len(), cols0 + 1);
        assert_eq!(t.rows[2][0].col_span, 2, "the cell of the other row spans the new columns");
        assert_eq!(t.rows[0][2].v_merge, typeset::VMerge::Start);
        assert_eq!(t.rows[1][2].v_merge, typeset::VMerge::Continue);
        let grid = |r: &Vec<typeset::Cellbox>| r.iter().map(|c| c.col_span.max(1) as usize).sum::<usize>();
        assert!(t.rows.iter().all(|r| grid(r) == grid(&t.rows[0])), "the grid must stay rectangular");
        // The split survives a save as docx (gridSpan, vMerge)
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&this.doc, &mut buf).expect("write");
        buf.set_position(0);
        let (back, _) = ooxml::read(buf).expect("read");
        let b = back.tables().next().unwrap();
        let shape = |t: &typeset::Table| t.rows.iter().map(|r| r.iter().map(|c| (c.col_span.max(1), c.v_merge)).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(shape(b), shape(t), "the split table changes on a round trip");
    });
}

#[gpui::test]
fn the_search_panel_options_and_buttons(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_text(this, "Cat cat concat");
        this.lp_select(2);
        assert!(this.nav_open && this.find_open && this.nav_tab == 2);
        this.find_ed = Editor::new("cat");
        // Not case sensitive by default, as in Euro-Office: the first match is "Cat"
        this.ed.move_to(0, false);
        this.find_next();
        assert_eq!(this.ed.selection(), 0..3);
        this.find_next();
        assert_eq!(this.ed.selection(), 4..7);
        this.find_prev();
        assert_eq!(this.ed.selection(), 0..3);
        // Whole words only leaves "concat" out
        this.find_whole = true;
        this.ed.move_to(7, false);
        this.find_next();
        assert_eq!(this.ed.selection(), 0..3);
        // Case sensitive: only "cat" and "concat" match the lower case
        this.find_whole = false;
        this.find_case = true;
        this.ed.move_to(0, false);
        this.find_next();
        assert_eq!(this.ed.selection(), 4..7);
        // Replace all keeps going after each replacement
        this.find_case = false;
        this.repl_ed = Editor::new("cat cat");
        this.replace_all();
        assert_eq!(this.ed.text(), "cat cat cat cat concat cat");
        this.lp_select(0);
        assert!(!this.find_open);
    });
}

#[gpui::test]
fn a_strip_icon_opens_its_panel_the_same_icon_collapses_it_and_another_icon_switches(cx: &mut gpui::TestAppContext) {
    use crate::rpanel::RpKind;
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.run_cmd("instable-go", cx);
        this.switch_target(Target::Cell { table: 0, row: 1, col: 1 });
        assert!(this.rp_open && !this.rp_folded);
        // The icon of the panel that is shown collapses it, and the strip stays
        assert!(this.rp_press_icon(RpKind::Paragraph));
        assert!(this.rp_folded && this.rp_open);
        assert!(this.rp_width() < crate::panels::RP_PANEL_W);
        // The same icon again opens it
        this.rp_press_icon(RpKind::Paragraph);
        assert!(!this.rp_folded);
        assert_eq!(this.rp_kind_shown(), RpKind::Paragraph);
        // Another icon switches without collapsing
        this.rp_press_icon(RpKind::Table);
        assert!(!this.rp_folded);
        assert_eq!(this.rp_kind_shown(), RpKind::Table);
        // Pressing it again collapses; another icon opens that panel from the collapsed state
        this.rp_press_icon(RpKind::Table);
        assert!(this.rp_folded);
        this.rp_press_icon(RpKind::Paragraph);
        assert!(!this.rp_folded);
        assert_eq!(this.rp_kind_shown(), RpKind::Paragraph);
    });
}

/// The indents that come from the style are shown by the panel and the ruler, and changing one of
/// them leaves the others with the style
#[gpui::test]
fn the_panel_and_the_ruler_show_the_indents_of_the_style(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_text(this, "One paragraph");
        this.doc.styles.push(typeset::StyleInfo {
            id: "hang".into(),
            name: "Hang".into(),
            kind: "paragraph".into(),
            para: typeset::StyleParaLook { left_twips: Some(1134), right_twips: Some(567), first_line_twips: Some(-567), ..Default::default() },
            ..Default::default()
        });
        this.para(|p| p.style_id = Some("hang".into()));
        this.relayout();
        assert_eq!(this.rp_current_item("p-sp"), 2, "the special indent is hanging");
        assert!((this.rp_value_num("p-isp") - 1.0).abs() < 0.01);
        let r = this.ruler_paragraph().expect("the ruler's paragraph");
        assert!((r.left_mm - 20.0).abs() < 0.1 && (r.first_line_mm + 10.0).abs() < 0.1 && (r.right_mm - 10.0).abs() < 0.1);
        // The left indent alone is stated now, 0 included; the rest stays with the style
        this.rp_apply("p-il", 0.0);
        let p = para0(this);
        assert_eq!(this.rp_indent_eff(&p), (0.0, 567.0, -567.0));
        this.rp_pick("p-sp", 0);
        let p = para0(this);
        assert_eq!(this.rp_indent_eff(&p), (0.0, 567.0, 0.0));
    });
}

/// A paragraph that names no style follows the default paragraph style of the file
/// (`w:style w:default="1"`): the panel shows its spacing and line height, not `w:docDefaults`,
/// and the settings show its keepNext and widowControl
#[gpui::test]
fn the_panel_shows_the_default_style_of_a_paragraph_that_names_none(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_text(this, "One paragraph");
        this.doc.space_after_pt = Some(10.0);
        this.doc.line_spacing = Some(1.15);
        this.doc.styles.retain(|s| !(s.default && s.kind == "paragraph"));
        this.doc.styles.push(typeset::StyleInfo {
            id: "Normal".into(),
            name: "Normal".into(),
            kind: "paragraph".into(),
            default: true,
            para: typeset::StyleParaLook {
                space_after_pt: Some(0.0),
                line_pt: Some((18.0, true)),
                keep_next: Some(true),
                widow_control: Some(false),
                ..Default::default()
            },
            ..Default::default()
        });
        this.para(|p| p.style_id = None);
        this.relayout();
        let p = para0(this);
        assert_eq!(p.style_id, None);
        assert_eq!(this.rp_space_eff(&p), (0.0, 0.0));
        assert_eq!(this.rp_line_eff(&p).0, Some((18.0, true)));
        assert_eq!(this.rp_flow_eff(&p), (false, true, false, false));
    });
}

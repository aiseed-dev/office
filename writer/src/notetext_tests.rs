//! Typing in footnotes and endnotes on the page

use crate::*;

fn para(t: &str) -> typeset::Paragraph {
    typeset::Paragraph { line_spacing: 1.0, runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }
}

fn mark(id: &str, endnote: bool) -> typeset::Run {
    typeset::Run { text: String::new(), size_pt: None, font: None, fmt: typeset::CharFormat { footnote: Some(typeset::FootnoteRef { id: id.into(), endnote }), ..Default::default() } }
}

/// Two pages: a footnote on each and an endnote
fn open(cx: &mut gpui::TestAppContext) -> gpui::Entity<Writer> {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        let mut d = Document::plain(&(0..60).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n"));
        for (i, id, end) in [(2, "1", false), (3, "2", false), (55, "3", false), (56, "4", true)] {
            if let typeset::Block::Para(p) = &mut d.blocks[i] {
                p.runs.push(mark(id, end));
            }
        }
        d.footnotes = [("1", false, "first note"), ("2", false, "second note"), ("3", false, "third note"), ("4", true, "end note")]
            .map(|(id, endnote, t)| typeset::Footnote { id: id.into(), endnote, paragraphs: vec![para(t)], added: false, edited: false })
            .into();
        this.set_doc(d);
        this.view_h_px = 800.0;
        this.lay();
    });
    w
}

/// Presses before the letter at `byte` of a note
fn press(this: &mut Writer, note: usize, byte: usize) {
    let (k, lines) = this.note_lines(note).expect("the note is on no page");
    let l = lines.iter().rfind(|l| l.byte0 <= byte).unwrap();
    let (x, y) = (l.x_at(byte - l.byte0), this.page_top(k) + l.y_mm - 1.0);
    let pb = this.page_box();
    this.click_at(pb.px_x(x + this.left_at(y)), pb.px_y(y), false);
}

fn text(this: &Writer, i: usize) -> String {
    typeset::paras_text(&this.doc.footnotes[i].paragraphs)
}

fn typed(this: &mut Writer, t: &str) {
    this.before_edit(true);
    this.editor().insert(t);
    this.on_edited();
}

#[gpui::test]
fn a_press_on_a_note_puts_the_caret_in_it_and_typing_goes_there(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, _| {
        let body = this.doc.body_text();
        for (i, at, want) in [(0, 6, "first new note"), (1, 7, "second new note"), (2, 6, "third new note"), (3, 4, "end new note")] {
            press(this, i, at);
            assert_eq!(this.note_here(), Some(i));
            assert_eq!(this.hf_ed.cursor(), at, "the caret of note {i}");
            typed(this, "new ");
            assert_eq!(text(this, i), want);
            assert!(this.doc.footnotes[i].edited);
            // drawn at once, and the caret goes with it
            let (_, lines) = this.note_lines(i).unwrap();
            assert!(lines.iter().any(|l| l.text().contains("new ")), "note {i} is not drawn");
            assert!(this.hf_caret().is_some());
            this.undo_step();
            assert_eq!((this.note_here(), this.hf_ed.cursor()), (Some(i), at), "undo of note {i}");
            assert!(!text(this, i).contains("new"));
            this.redo_step();
            assert_eq!(text(this, i), want);
        }
        assert_eq!(this.doc.body_text(), body);
        assert!(typeset::paras_text(&this.doc.footer.paragraphs).is_empty(), "the footer was not touched");
    });
}

#[gpui::test]
fn keys_and_formats_work_in_a_note(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, cx| {
        press(this, 1, 6);
        typed(this, "\n");
        assert_eq!(this.doc.footnotes[1].paragraphs.len(), 2);
        let (_, lines) = this.note_lines(1).unwrap();
        assert_eq!(lines.iter().map(|l| l.byte0).collect::<Vec<_>>(), [0, 7]);
        this.hf_ed.move_to(2, false);
        this.hf_move_line(true, false);
        assert!(this.hf_ed.cursor() >= 7, "the arrow goes to the second line: {}", this.hf_ed.cursor());
        this.hf_ed.move_to(0, false);
        this.hf_ed.move_to(6, true);
        this.run_cmd("bold", cx);
        let p = &this.doc.footnotes[1].paragraphs[0];
        assert!(p.runs.iter().all(|r| r.fmt.bold), "{:?}", p.runs);
        assert!(!this.doc.paragraphs().any(|p| p.runs.iter().any(|r| r.fmt.bold)));
        // A drag selects in the note, and a press in the body goes back to the body
        press(this, 1, 0);
        let (k, lines) = this.note_lines(1).unwrap();
        let y = this.page_top(k) + lines[0].y_mm - 1.0;
        this.hf_point_to(lines[0].x_at(3), y, true);
        assert_eq!(this.hf_ed.selection(), 0..3);
        let l = this.page.lines[1].clone();
        let pb = this.page_box();
        let y = this.page_top(0) + l.y_mm - this.page_offsets[0];
        this.click_at(pb.px_x(this.left_at(y) + 2.0), pb.px_y(y - 1.0), false);
        assert_eq!(this.note_here(), None);
        typed(this, "Z");
        assert!(this.doc.body_text().contains('Z') && !text(this, 1).contains('Z'));
    });
}

#[gpui::test]
fn a_new_note_takes_the_caret_and_the_header_is_opened_from_a_note(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, cx| {
        this.ed.move_to(3, false);
        this.run_cmd("footnote", cx);
        assert_eq!(this.note_here(), Some(4));
        assert!(this.fl_job.is_none());
        typed(this, "new one");
        assert_eq!(text(this, 4), "new one");
        assert_eq!(this.hf_open(), None);
        this.open_hf(false);
        assert_eq!((this.note_here(), this.hf_open()), (None, Some(false)));
        typed(this, "head");
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "head");
        assert_eq!(text(this, 4), "new one");
        this.open_hf(false);
        // Replaced from the search box, and in the note being edited
        press(this, 0, 0);
        this.find_ed = Editor::new("note");
        this.repl_ed = Editor::new("remark");
        this.replace_all();
        assert_eq!([0, 1, 2, 3].map(|i| text(this, i)), ["first remark", "second remark", "third remark", "end remark"]);
    });
}

#[gpui::test]
fn a_note_of_a_single_page_with_a_tall_header_is_pressed_where_it_is_drawn(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        let mut d = Document::plain("one page");
        d.header.paragraphs = (0..8).map(|i| para(&format!("header {i}"))).collect();
        this.set_doc(d);
        this.run_cmd("footnote", cx);
        typed(this, "a note");
        press(this, 0, 2);
        assert_eq!((this.note_here(), this.hf_ed.cursor()), (Some(0), 2));
    });
}

#[gpui::test]
fn a_note_in_an_empty_paragraph_after_a_floating_table_is_shown(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        let mut t = typeset::Table::default();
        t.rows = vec![vec![typeset::Cellbox { paragraphs: vec![para("cell")], ..Default::default() }]];
        t.float_y_mm = Some(0.0);
        let mut d = Document::plain("before");
        d.blocks.extend([typeset::Block::Table(t), typeset::Block::Para(Default::default()), typeset::Block::Para(para("after"))]);
        this.set_doc(d);
        this.ed.move_to("before\n".len(), false);
        this.run_cmd("footnote", cx);
        assert_eq!(this.note_here(), Some(0));
        typed(this, "shown");
        assert_eq!(text(this, 0), "shown");
    });
}

/// Notes in a text of columns: each is printed once, under the column of its mark, and the text of
/// that column ends above it
#[gpui::test]
fn notes_of_columns_stand_under_their_column(cx: &mut gpui::TestAppContext) {
    for sections in [false, true] {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let long = "a text of some words that fills the column line by line and goes on ".repeat(8);
            let mut d = Document::plain("");
            d.blocks = (0..40).map(|_| typeset::Block::Para(para(&long))).collect();
            let two = typeset::PageSetup { columns: 2, ..Default::default() };
            d.page = Some(two);
            if sections {
                let typeset::Block::Para(p) = &mut d.blocks[2] else { unreachable!() };
                p.sect = Some(typeset::SectionBreak {
                    raw: String::new(),
                    page: typeset::PageSetup { columns: 1, ..two },
                    continuous: true,
                    hf: Default::default(),
                });
            }
            this.set_doc(d);
            this.pg = if sections { typeset::PageSetup { columns: 1, ..two } } else { two };
            this.lay();
            let pages = this.page_tops.len();
            for k in [5usize, 9, 11, 14, 17, 20, 26, 30] {
                this.hf_edit = None;
                this.ed.move_to(k * (long.len() + 1) + 100, false);
                this.run_cmd("footnote", cx);
                assert!(this.note_here().is_some(), "sections {sections} paragraph {k}: {}", this.status);
                typed(this, "the text of the note, long enough for the column to need two lines of it");
            }
            assert_eq!(this.page_notes.iter().map(|n| n.len()).sum::<usize>(), 8);
            assert!(this.page_tops.len() <= pages + 1, "{} pages, {pages} before", this.page_tops.len());
            let mut cols = std::collections::BTreeSet::new();
            for i in 0..8 {
                let (k, ls) = this.note_lines(i).unwrap();
                let top = this.page_top(k);
                let (y0, x0) = (top + ls[0].y_mm - 4.0, ls[0].x_at(0));
                cols.insert((x0 / 20.0) as i32);
                for l in this.page.lines.iter().filter(|l| l.y_mm >= top && l.y_mm < top + this.pg.h_mm) {
                    let right = l.x_at(l.cells.len());
                    let across = l.x_at(0) < x0 + 70.0 && right > x0;
                    assert!(!across || l.y_mm < y0, "sections {sections} note {i}: text at {} below {y0}", l.y_mm);
                }
                press(this, i, 4);
                assert_eq!((this.note_here(), this.hf_ed.cursor()), (Some(i), 4));
            }
            assert_eq!(cols.len(), 2, "sections {sections}: the notes stand under both columns");
        });
    }
}

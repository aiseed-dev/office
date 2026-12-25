//! Find and Replace in every text of the document (Euro-Office, `CDocument.Search`)

use crate::findall::Place;
use crate::*;

pub(crate) struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn para(t: &str) -> typeset::Paragraph {
    typeset::Paragraph {
        runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
        ..Default::default()
    }
}

/// body "a key", a table cell "key", a header and a footer with "key", and a footnote
pub(crate) fn doc() -> Document {
    let mut d = Document::plain("");
    let mut first = para("a key");
    first.runs.push(typeset::Run {
        // as read from a docx: the mark holds no letters
        text: String::new(),
        size_pt: None,
        font: None,
        fmt: typeset::CharFormat { footnote: Some(typeset::FootnoteRef { id: "1".into(), endnote: false }), ..Default::default() },
    });
    let cell = typeset::Cellbox { paragraphs: vec![para("key in a cell")], ..Default::default() };
    d.blocks = vec![
        typeset::Block::Para(first),
        typeset::Block::Table(typeset::Table { col_mm: vec![60.0], rows: vec![vec![cell]], ..Default::default() }),
        typeset::Block::Para(para("Key at the end")),
    ];
    d.header.paragraphs = vec![para("top"), para("head key")];
    d.footer.paragraphs = vec![para("foot key")];
    d.footnotes = vec![typeset::Footnote { id: "1".into(), endnote: false, paragraphs: vec![para("note key")], added: true, edited: false }];
    d
}

pub(crate) fn open(cx: &mut gpui::TestAppContext) -> gpui::Entity<Writer> {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let _ = cx.add_window(|_, _| Blank);
    w.update(cx, |this, _| {
        this.native = false;
        this.view_only = false;
        this.set_doc(doc());
        this.lay();
        this.find_ed = Editor::new("key");
        this.find_open = true;
    });
    w
}

fn here(this: &Writer) -> String {
    let hits = this.find_hits();
    let i = this.find_current(&hits).expect("no match is selected");
    let h = &hits[i];
    let name = match h.place {
        Place::Body => "body",
        Place::Cell(..) => "cell",
        Place::Note(_) => "note",
        Place::HeadFoot { footer: false, .. } => "header",
        Place::HeadFoot { footer: true, .. } => "footer",
        _ => "drawing",
    };
    format!("{name} {}", i + 1)
}

#[gpui::test]
fn next_and_previous_go_through_every_text(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, _| {
        let seen: Vec<String> = (0..7)
            .map(|_| {
                this.find_next();
                here(this)
            })
            .collect();
        assert_eq!(seen, ["body 1", "cell 2", "body 3", "header 4", "footer 5", "note 6", "body 1"]);
        this.find_prev();
        assert_eq!(here(this), "note 6");
        this.find_prev();
        assert_eq!(here(this), "footer 5");
        this.find_prev();
        assert_eq!(here(this), "header 4");
        assert_eq!(this.hf_edit, Some(false), "the header is opened");
        assert_eq!(&this.hf_ed.text()[this.hf_ed.selection()], "key");
    });
}

#[gpui::test]
fn replace_all_is_one_step_of_undo(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, _| {
        this.repl_ed = Editor::new("lock");
        this.replace_all();
        assert_eq!(this.find_replaced, Some(("key".into(), 6)));
        assert!(this.doc.body_text().starts_with("a lock"));
        assert!(this.doc.body_text().ends_with("lock at the end"));
        assert_eq!(cell_text(&this.doc.tables().next().unwrap().rows[0][0]), "lock in a cell");
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "top\nhead lock");
        assert_eq!(typeset::paras_text(&this.doc.footer.paragraphs), "foot lock");
        assert_eq!(typeset::paras_text(&this.doc.footnotes[0].paragraphs), "note lock");
        this.undo_step();
        assert!(this.doc.body_text().starts_with("a key"));
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "top\nhead key");
        assert_eq!(typeset::paras_text(&this.doc.footnotes[0].paragraphs), "note key");
        assert_eq!(cell_text(&this.doc.tables().next().unwrap().rows[0][0]), "key in a cell");
    });
}

#[gpui::test]
fn replace_one_in_a_header(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, _| {
        this.repl_ed = Editor::new("lock");
        for _ in 0..4 {
            this.find_next();
        }
        assert_eq!(here(this), "header 4");
        this.replace_current();
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "top\nhead lock");
        assert_eq!(here(this), "footer 4", "goes on to the next match");
    });
}

#[gpui::test]
fn replace_is_refused_in_a_protected_document(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, _| {
        this.doc.protection = Some("readOnly".into());
        this.repl_ed = Editor::new("lock");
        this.find_next();
        this.replace_current();
        this.replace_all();
        assert!(this.doc.body_text().starts_with("a key"));
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "top\nhead key");
    });
}

#[gpui::test]
fn replace_all_with_track_changes_records_every_text(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, _| {
        this.track = true;
        this.track_base = Some(crate::track::TrackBase::of(&this.doc));
        this.repl_ed = Editor::new("lock");
        this.replace_all();
        let x = ooxml::write_document_xml(&this.doc_for_save(None));
        assert!(x.contains("<w:ins ") && x.contains("<w:del "), "{x}");
        for part in [&this.doc.header.paragraphs, &this.doc.footer.paragraphs] {
            let p = part.last().unwrap();
            assert!(p.runs.iter().any(|r| r.fmt.rev.is_some()) && !p.rev.deleted.is_empty(), "{p:?}");
        }
    });
}

/// The keys of the search box stay in it while a match in a text box is selected
#[gpui::test]
fn the_search_box_keeps_its_keys_with_a_text_box_selected(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    let vis = cx.add_window(|_, _| Blank);
    let _ = vis.update(cx, |_, window, cx| {
        w.update(cx, |this, cx| {
            this.find_focus = true;
            this.shape_text = Some(0);
            this.shape_ed = Editor::new("box key text");
            this.enter(&ui::Enter, window, cx);
            assert_eq!(this.find_ed.text(), "key", "Enter goes to the next match");
            assert!(this.shape_text.is_none(), "and leaves the text box");
        })
    });
}

/// Backspace and Delete in the search box change its text, not what is selected in the document
#[gpui::test]
fn deleting_in_the_search_box_leaves_the_document(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    let vis = cx.add_window(|_, _| Blank);
    let _ = vis.update(cx, |_, window, cx| {
        w.update(cx, |this, cx| {
            let before = this.doc.body_text();
            this.select_all_doc();
            this.find_focus = true;
            let n = this.find_ed.text().len();
            this.find_ed.move_to(n, false);
            this.backspace(&ui::Backspace, window, cx);
            assert_eq!(this.find_ed.text(), "ke");
            this.select_all_doc();
            this.find_ed.move_to(0, false);
            this.delete(&ui::Delete, window, cx);
            assert_eq!(this.find_ed.text(), "e");
            assert_eq!(this.doc.body_text(), before, "the document is as it was");
            assert_eq!(this.doc.tables().count(), 1);
        })
    });
}

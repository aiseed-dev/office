//! The marks of the footnotes of a file hold no letters: deleting the text beside one keeps
//! it, and Backspace after it takes it

use crate::findall_tests::{open, Blank};
use crate::*;

#[gpui::test]
fn replacing_the_word_before_a_note_mark_keeps_the_mark(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    w.update(cx, |this, _| {
        this.repl_ed = Editor::new("lock");
        this.replace_all();
        let marks: Vec<String> = this.doc.paragraphs().flat_map(|p| p.runs.iter()).filter(|r| r.fmt.footnote.is_some()).map(|r| r.text.clone()).collect();
        assert_eq!(marks, [""], "{:?}", this.doc.paragraphs().next().unwrap().runs);
    });
}

/// Backspace right after a note mark takes the mark, as in Euro-Office; the letter before it
/// stays. Deleting the letter before the mark from in front of it keeps the mark
#[gpui::test]
fn backspace_after_a_note_mark_takes_the_mark_only(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    let win = cx.add_window(|_, _| Blank);
    let marks = |this: &Writer| this.doc.paragraphs().flat_map(|p| p.runs.iter()).filter(|r| r.fmt.footnote.is_some()).count();
    win.update(cx, |_, window, app| {
        w.update(app, |this, cx| {
            this.ed.move_to("a key".len(), false);
            this.new_action();
            this.backspace(&ui::Backspace, window, cx);
            assert_eq!((marks(this), this.doc.body_text().lines().next()), (0, Some("a key")));
            this.new_action();
            this.undo(&ui::Undo, window, cx);
            assert_eq!(marks(this), 1, "Undo brings the mark back");
            // the letter before the mark, selected and deleted
            this.ed.move_to("a ke".len(), false);
            this.ed.move_to("a key".len(), true);
            this.new_action();
            this.backspace(&ui::Backspace, window, cx);
            assert_eq!((marks(this), this.doc.body_text().lines().next()), (1, Some("a ke")));
        })
    })
    .unwrap();
}

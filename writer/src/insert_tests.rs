//! The Insert tab: what loses text or settings or puts things in the wrong place
//! (2026-12-22, comparison with Euro-Office 9.3.8).

use crate::*;

struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn setup(cx: &mut gpui::TestAppContext) -> (gpui::WindowHandle<Blank>, gpui::Entity<Writer>) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let win = cx.add_window(|_, _| Blank);
    (win, w)
}

fn with<R>(
    win: &gpui::WindowHandle<Blank>,
    w: &gpui::Entity<Writer>,
    cx: &mut gpui::TestAppContext,
    f: impl FnOnce(&mut Writer, &mut gpui::Window, &mut gpui::Context<Writer>) -> R,
) -> R {
    win.update(cx, |_, window, app| w.update(app, |this, cx| f(this, window, cx))).unwrap()
}

fn fresh(this: &mut Writer, text: &str) {
    this.native = false;
    this.view_only = false;
    this.set_doc(Document::plain(text));
    this.lay();
}

#[gpui::test]
fn tab_in_the_link_dialog_goes_to_the_next_box_and_enter_is_ok(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, "one garden gate");
        this.ed.move_to(5, false);
        let before = this.doc.clone();
        this.dlg_open_link();
        assert_eq!(this.rp_field, Some("s-url"));
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(this.rp_field, Some("s-disp"), "Tab goes to the next box");
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(this.rp_field, Some("s-tip"));
        this.a_shift_tab(&ui::ShiftTab, window, cx);
        assert_eq!(this.rp_field, Some("s-disp"), "Shift+Tab goes back");
        assert!(this.doc == before, "the paragraph behind the dialog is not touched");
        // Enter in a box is OK: the address is taken and the dialog closes
        this.rp_begin("s-url");
        this.rp_ed = Editor::new("https://example.com/");
        this.enter(&ui::Enter, window, cx);
        assert!(this.dlg.is_none(), "Enter in a box of the dialog is OK");
    });
}

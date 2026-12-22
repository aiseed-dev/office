//! Pictures: what a change of size, a reset to the actual size and a replacement do to the
//! document and to Undo, and that `wp:extent` and `a:ext` of the saved picture agree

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

/// A PNG of `w` x `h` pixels in a file of the private temp folder
pub(crate) fn png_file(name: &str, w: u32, h: u32, fill: &str) -> std::path::PathBuf {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="{w}" height="{h}" fill="{fill}"/></svg>"#);
    let (png, _, _) = ui::svg_to_png(svg.as_bytes(), 1.0).expect("png");
    let path = pyrun::private_tmp().join(name);
    std::fs::write(&path, png).expect("png written");
    path
}

/// A body with one picture of 80 mm x 40 mm (400 x 200 pixels) in the line, picked
fn with_picture(this: &mut Writer) {
    this.native = false;
    this.view_only = false;
    this.set_doc(Document::plain("before after"));
    this.lay();
    this.ed.move_to(7, false);
    let path = png_file("aiseed-office-picture-test.png", 400, 200, "#f0c850");
    this.insert_image_sized(&path, Some(80.0), None, true);
    this.lay();
    this.draw_sel = Some((paper::BoxKind::Inline, 0));
}

fn size_now(this: &Writer) -> (f32, f32) {
    let b = this.selection_box().expect("a picked picture");
    (b.w_mm, b.h_mm)
}

/// Every `wp:extent` of the saved document with the `a:ext` of its picture
fn extents(this: &Writer) -> Vec<((String, String), (String, String))> {
    let mut buf = std::io::Cursor::new(Vec::new());
    ooxml::write(&this.doc, &mut buf).expect("docx not written");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
    let pick = |s: &str, tag: &str| -> (String, String) {
        let i = s.find(tag).expect(tag);
        let seg = &s[i..i + s[i..].find('>').unwrap()];
        let g = |n: &str| {
            let k = seg.find(&format!("{n}=\"")).unwrap() + n.len() + 2;
            seg[k..k + seg[k..].find('"').unwrap()].to_string()
        };
        (g("cx"), g("cy"))
    };
    xml.split("<w:drawing>").skip(1).map(|d| (pick(d, "<wp:extent"), pick(d, "<a:ext "))).collect()
}

#[gpui::test]
fn a_new_size_from_the_panel_keeps_the_ratio_in_one_step_and_both_extents_agree(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        with_picture(this);
        assert_eq!(size_now(this), (80.0, 40.0));
        let steps = this.undo_stack.len();
        this.rp_apply("i-w", 6.0);
        let (pw, ph) = size_now(this);
        assert!((pw - 60.0).abs() < 0.1 && (ph - 30.0).abs() < 0.1, "{pw} x {ph}");
        assert_eq!(this.undo_stack.len(), steps + 1, "one Undo for one change of the width");
        for (a, b) in extents(this) {
            assert_eq!(a, b, "wp:extent and a:ext");
            assert!((a.0.parse::<f32>().unwrap() / 36000.0 - 60.0).abs() < 0.1);
        }
        this.undo_step();
        assert_eq!(size_now(this), (80.0, 40.0));
        // the height, too
        let steps = this.undo_stack.len();
        this.rp_apply("i-h", 2.0);
        let (pw, ph) = size_now(this);
        assert!((pw - 40.0).abs() < 0.1 && (ph - 20.0).abs() < 0.1, "{pw} x {ph}");
        assert_eq!(this.undo_stack.len(), steps + 1);
    });
}

#[gpui::test]
fn actual_size_and_replace_picture_are_one_step_each(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        with_picture(this);
        // 400 x 200 pixels at 96 dpi
        let steps = this.undo_stack.len();
        this.rp_press("i-actual");
        let (pw, ph) = size_now(this);
        assert!((pw - 400.0 * 25.4 / 96.0).abs() < 0.1 && (ph - 200.0 * 25.4 / 96.0).abs() < 0.1, "{pw} x {ph}");
        assert_eq!(this.undo_stack.len(), steps + 1);
        for (a, b) in extents(this) {
            assert_eq!(a, b);
        }
        this.undo_step();
        assert_eq!(size_now(this), (80.0, 40.0));
        // a picture of other pixels takes the place and the size of the one it replaces
        let path = png_file("aiseed-office-picture-test2.png", 100, 300, "#3050c0");
        let before = this.doc.inline_drawings()[0].bytes.clone();
        let steps = this.undo_stack.len();
        assert!(this.picture_replace(&path));
        assert_ne!(this.doc.inline_drawings()[0].bytes, before);
        assert_eq!(size_now(this), (80.0, 40.0));
        assert_eq!(this.undo_stack.len(), steps + 1);
        this.undo_step();
        assert_eq!(this.doc.inline_drawings()[0].bytes, before);
        // a file that is not a picture is refused and nothing changes
        let bad = pyrun::private_tmp().join("aiseed-office-picture-test.txt");
        std::fs::write(&bad, b"not a picture").unwrap();
        let steps = this.undo_stack.len();
        assert!(!this.picture_replace(&bad));
        assert_eq!(this.undo_stack.len(), steps);
    });
}

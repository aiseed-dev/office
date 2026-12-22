//! Cell styles (ECMA-376 18.8.7 to 18.8.10) and theme colours (18.8.3, 18.8.19): the gallery has
//! the list of Euro-Office, a cell given a style points to it in the saved file, and a colour
//! chosen from the theme is saved as theme and tint and follows a change of the theme.

use crate::*;
use std::io::Cursor;

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

fn save_and_open(book: &book::Book) -> (String, book::Book) {
    let mut buf = Cursor::new(Vec::new());
    sheet::xlsx::write(book, &mut buf).expect("write");
    let bytes = buf.into_inner();
    let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
    let mut styles = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/styles.xml").unwrap(), &mut styles).unwrap();
    let (b, _) = sheet::xlsx::read(Cursor::new(bytes)).expect("read");
    (styles, b)
}

#[gpui::test]
fn the_gallery_is_the_list_of_euro_office(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        let list = this.style_entries();
        assert_eq!(list.len(), 47);
        let by_group: Vec<usize> = (0..5).map(|g| list.iter().filter(|e| e.group == g).count()).collect();
        assert_eq!(by_group, [4, 8, 6, 24, 5]);
        // The order of the list: Normal, Neutral, Bad, Good
        let names: Vec<&str> = list.iter().take(4).map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Normal", "Neutral", "Bad", "Good"]);
        assert_eq!(list[18].name, "20% - Accent1");
        assert_eq!(list[42].name, "Currency");
        assert_eq!(list[46].name, "Comma [0]");
    });
}

#[gpui::test]
fn a_cell_given_a_style_points_to_it_in_the_saved_file(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        this.sheet_mut().set(p("A1"), book::Cell::input("Title"));
        this.sheet_mut().set(p("A2"), book::Cell::input("x"));
        this.cursor = p("A1");
        this.apply_style("cs_heading_1");
        // A format set on top of the style stays on it
        this.cursor = p("A2");
        this.apply_style("cs_accent2_40");
        this.fmt(|f| f.italic = true);
        let a1 = this.sheet().get(p("A1")).unwrap().fmt.clone();
        assert_eq!(a1.style.as_deref(), Some("Heading 1"));
        assert!(a1.bold && a1.size_c == Some(1500));
        let (xml, back) = save_and_open(&this.book);
        assert!(xml.contains(r#"<cellStyle name="Heading 1" xfId="1" builtinId="16"/>"#), "{xml}");
        assert!(xml.contains(r#"<cellStyle name="40% - Accent2" xfId="2" builtinId="35"/>"#), "{xml}");
        let sh = &back.sheets[0];
        let (b1, b2) = (&sh.get(p("A1")).unwrap().fmt, &sh.get(p("A2")).unwrap().fmt);
        assert_eq!(b1.style.as_deref(), Some("Heading 1"));
        assert_eq!(b2.style.as_deref(), Some("40% - Accent2"));
        assert!(b2.italic && b2.fill_theme == Some((5, 600)), "{b2:?}");
        // The look of the style is saved in the style and the cell points to it
        assert!(xml.contains(r#"<fgColor theme="5" tint="0.6"/>"#), "{xml}");
    });
}

#[gpui::test]
fn a_theme_colour_follows_the_theme_and_a_direct_colour_does_not(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        this.sheet_mut().set(p("A1"), book::Cell::input("a"));
        this.sheet_mut().set(p("A2"), book::Cell::input("b"));
        let th = this.book.theme.clone();
        let accent = book::theme::resolve(&th, 4, 0.4);
        this.cursor = p("A1");
        // The pick of a theme colour: the colour and its place in the theme
        this.fmt(|f| {
            f.fill = Some(accent.clone());
            f.fill_theme = Some((4, 400));
        });
        // The same colour typed as RGB is not a theme colour
        this.cursor = p("A2");
        this.fmt(|f| f.fill = Some(accent.clone()));
        assert_eq!(this.sheet().get(p("A2")).unwrap().fmt.fill_theme, None);
        // A direct colour on a themed cell drops the theme
        this.cursor = p("A1");
        this.fmt(|f| f.color = Some("FF0000".into()));
        assert_eq!(this.sheet().get(p("A1")).unwrap().fmt.fill_theme, Some((4, 400)));
        let (xml, _) = save_and_open(&this.book);
        assert!(xml.contains(r#"<fgColor theme="4" tint="0.4"/>"#), "{xml}");
        assert!(xml.contains(&format!(r#"<fgColor rgb="FF{accent}"/>"#)), "{xml}");
        // Another theme: the themed cell changes, the other does not
        this.pick_kind = "scheme";
        this.apply_pick("warm", cx);
        let a1 = this.sheet().get(p("A1")).unwrap().fmt.clone();
        let a2 = this.sheet().get(p("A2")).unwrap().fmt.clone();
        assert_eq!(a1.fill.as_deref(), Some(book::theme::resolve(&this.book.theme, 4, 0.4).as_str()));
        assert_ne!(a1.fill, a2.fill);
        assert_eq!(a2.fill.as_deref(), Some(accent.as_str()));
        // Drawing a border with a theme colour pen keeps the theme colour
        this.pen_color = u32::from_str_radix(&book::theme::resolve(&this.book.theme, 6, 0.0), 16).ok();
        this.pen_theme = Some((6, 0));
        this.cursor = p("A2");
        this.apply_borders("bottom_border");
        let b = this.sheet().get(p("A2")).unwrap().fmt.borders;
        assert_eq!(b.themes[1], Some((6, 0)));
        let (xml, back) = save_and_open(&this.book);
        assert!(xml.contains(r#"<bottom style="thin"><color theme="6"/>"#), "{xml}");
        assert_eq!(back.sheets[0].get(p("A2")).unwrap().fmt.borders.themes[1], Some((6, 0)));
    });
}

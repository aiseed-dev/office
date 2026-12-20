//! A window that shows the chrome widgets of `ui` side by side, for comparing them with
//! Euro-Office (`cargo run -p officework --example chrome_gallery`, `GALLERY_DARK=1` for the
//! dark theme). Not part of the app.

use gpui::{div, prelude::*, px, size, App, Bounds, Context, Render, SharedString, Window, WindowBounds, WindowOptions};
use gpui_platform::application;
use std::rc::Rc;
use ui::theme::{chrome, App as Which};

struct Gallery {
    dark: bool,
    sheet: bool,
    vy: f32,
    hx: f32,
    vbar: Rc<ui::scrollbar::BarState>,
    hbar: Rc<ui::scrollbar::BarState>,
    zoom: u32,
    zoom_menu: bool,
    sub: Option<SharedString>,
    shown: usize,
    home: bool,
    more: bool,
    check: bool,
    styles: bool,
}

impl Render for Gallery {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(self.dark, if self.sheet { Which::Sheet } else { Which::Doc });
        ui::theme::set_dark(self.dark);
        let s = 1.0;
        let tabs = vec![
            ui::winbar::Tab { title: "doc.docx".into(), kind: ui::glyph::TabIcon::Doc, draft: false, tip: None },
            ui::winbar::Tab { title: "ledger.xlsx".into(), kind: ui::glyph::TabIcon::Sheet, draft: true, tip: None },
        ];
        let bar = ui::winbar::tab_bar(&tabs, self.shown, self.home, "aiseed office", &c, s, false, cx,
            |v: &mut Gallery, _| v.home = true,
            |v, i, _| { v.shown = i; v.home = false },
            |_, _, _| {},
            |_, w, _| w.remove_window());
        let title = ui::winbar::title_row(&[("save", "save"), ("print", "print"), ("undo", "undo"), ("redo", "redo")],
            "doc.docx", false, "D", &c, s, cx, |_: &mut Gallery, _, _| {}, None);
        let m = ui::scrollbar::Metrics { content: 3000.0, view: 400.0, offset: self.vy, step: 40.0 };
        let hm = ui::scrollbar::Metrics { content: 1400.0, view: 500.0, offset: self.hx, step: 40.0 };
        let vb = ui::scrollbar::vbar("gv", &self.vbar, m, &c, s, cx, |v: &mut Gallery, o, _| v.vy = o);
        let hb = ui::scrollbar::hbar("gh", &self.hbar, hm, &c, s, cx, |v: &mut Gallery, o, _| v.hx = o);
        let o = ui::ruler::Options::new(ui::ruler::Unit::Cm, 1.0, s);
        let page = ui::ruler::Page { start: 20.0, length_mm: 210.0, margin_a_mm: 30.0, margin_b_mm: 20.0 };
        let para = ui::ruler::Paragraph { left_mm: 10.0, first_line_mm: -5.0, right_mm: 5.0, tabs: vec![(60.0, ui::ruler::TabKind::Left), (100.0, ui::ruler::TabKind::Center)] };
        let hr = ui::ruler::hruler(&page, Some(&para), &o, &c, Default::default());
        let vpage = ui::ruler::Page { start: 10.0, length_mm: 297.0, margin_a_mm: 25.0, margin_b_mm: 25.0 };
        let vr = ui::ruler::vruler(&vpage, &o, &c);
        let items = vec![
            ui::menu::Item::new("cut", "Cut").icon("cut").shortcut("Ctrl+X"),
            ui::menu::Item::new("copy", "Copy").icon("copy"),
            ui::menu::Item::new("paste", "Paste").disabled(),
            ui::menu::Item::separator(),
            ui::menu::Item::new("bold", "Bold").checked(true),
            ui::menu::Item::new("more", "More").submenu(vec![ui::menu::Item::new("a", "Alpha"), ui::menu::Item::new("b", "Beta")]),
        ];
        let menu = ui::menu::menu("m", &items, self.sub.as_deref(), &c, s, cx, |_: &mut Gallery, _, _, _| {}, |v, sub, _| v.sub = sub);
        let zoom = ui::zoom::control("z", self.zoom, self.zoom_menu, true, &c, s, cx,
            |v: &mut Gallery, a, _| { if let Some(p) = a.apply(v.zoom) { v.zoom = p } },
            |v, open, _| v.zoom_menu = open);
        let combo = ui::controls::combo("cb", "Arial", false, true, &c, s, cx, |_: &mut Gallery, _| {});
        let spin = ui::controls::spinner("sp", "1.15", true, &c, s, cx, |_: &mut Gallery, _, _| {});
        use ui::ribbonw as rw;
        let st = rw::State::default();
        let big = |cx: &mut Context<Self>, id: &str, icon: &str, label: &str| {
            let w = rw::large_width(label, s);
            rw::large_button(id.to_string(), icon, label, false, st, w, &c, s, cx, |_: &mut Gallery, _| {})
        };
        let g1 = {
            let g = div().flex().flex_row().gap(px(2.0)).pl(px(6.0)).child(big(cx, "b1", "paste", "Paste")).child(big(cx, "b2", "print", "Data validation"));
            rw::Group { width: 6.0 + rw::large_width("Paste", s) + rw::large_width("Data validation", s) + 2.0, el: g.into_any_element() }
        };
        let g2 = {
            let a = rw::small_button("s1", Some("undo"), Some("Undo"), false, rw::State { on: true, disabled: false }, &c, s, cx, |_: &mut Gallery, _| {});
            let b = rw::small_button("s2", Some("redo"), None, true, st, &c, s, cx, |_: &mut Gallery, _| {});
            let ck = rw::check_box("ck", "Gridlines", self.check, false, &c, s, cx, |v: &mut Gallery, on, _| v.check = on);
            let g = div().flex().flex_col().gap(px(12.0)).child(div().flex().flex_row().gap(px(2.0)).child(a).child(b)).child(ck);
            rw::Group { width: 160.0, el: g.into_any_element() }
        };
        let g3 = {
            let items: Vec<rw::Sample> = ["Normal", "Neutral", "Bad", "Good", "Input", "Output", "Note"].iter().map(|n| rw::Sample { id: (*n).into(), label: (*n).into(), bg: Some(c.pane), fg: c.text, size: 12.0, bold: false, border: None }).collect();
            let g = rw::gallery("gal", &items, Some("Good"), rw::GalleryShape::CELL_STYLES, self.styles, &c, s, cx, |_: &mut Gallery, _, _| {}, |v, o, _| v.styles = o);
            rw::Group { width: 350.0, el: g.into_any_element() }
        };
        let g4 = rw::Group { width: 200.0, el: div().w(px(200.0)).child(ui::controls::combo("nf", "General", false, true, &c, s, cx, |_: &mut Gallery, _| {})).into_any_element() };
        let avail = if std::env::var("GALLERY_NARROW").is_ok() { 420.0 } else { 900.0 };
        let card = ui::theme::ribbon_card(div().px(px(6.0)).child(rw::card("card", vec![g1, g2, g3, g4], avail, self.more, &c, s, cx, |v: &mut Gallery, o, _| v.more = o).w(px(avail))), &c, s);
        div().size_full().flex().flex_col().bg(c.pane).text_color(c.text)
            .child(bar).child(title).child(card)
            .child(div().flex_1().flex().flex_row().gap_4().p_4()
                .child(div().flex().flex_col().gap_2().w(px(520.0))
                    .child(div().flex().flex_row().child(div().w(px(25.0))).child(hr))
                    .child(div().flex().flex_row().h(px(300.0)).child(vr)
                        .child(div().flex_1().bg(c.paper).h_full())
                        .child(vb))
                    .child(div().flex().flex_row().child(div().w(px(25.0))).child(div().flex_1().child(hb))))
                .child(div().flex().flex_col().gap_4().w(px(240.0)).child(menu).child(div().w(px(160.0)).child(combo)).child(div().w(px(100.0)).child(spin)))
                .child(div().flex_1()))
            .child(div().h(px(32.0)).bg(c.toolbar).border_t_1().border_color(c.border).flex().items_center().justify_end().px_3().child(zoom))
    }
}

fn main() {
    application().with_assets(ui::Icons).run(|cx: &mut App| {
        let dark = std::env::var("GALLERY_DARK").is_ok();
        let sheet = std::env::var("GALLERY_SHEET").is_ok();
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1100.0), px(640.0)), cx))), ..Default::default() },
            move |_, cx| cx.new(|_| Gallery { dark, sheet, vy: 0.0, hx: 0.0, vbar: ui::scrollbar::BarState::new(), hbar: ui::scrollbar::BarState::new(), zoom: 100, zoom_menu: false, sub: Some("more".into()), shown: 0, home: false, more: std::env::var("GALLERY_MORE").is_ok(), check: true, styles: std::env::var("GALLERY_STYLES").is_ok() }),
        )
        .unwrap();
        cx.activate(true);
    });
}

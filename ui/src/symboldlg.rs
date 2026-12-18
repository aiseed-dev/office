//! Euro-Office's "Symbol" window (`SymbolTableDialog.js`, `symboltable.less`), drawn once for
//! writer and calc: the title, the switcher of the two tabs, the font and range combos, the grid
//! of 31 × 33 px cells with its scroll bar, the recent row, the code field with the font name,
//! the list of special characters and the buttons Insert and Close. The state and the keys are
//! `face::symbols`; the host owns a [`SymbolDlg`], draws [`window`] and gets every press as an
//! [`Ev`] through [`Host::sym_event`].
//!
//! ```text
//! ui::symboldlg::window(&Args { dlg, hex, hex_focus, filter, fonts, c, us }, cx)
//! ```

use crate::glyph::{glyph, Glyph};
use crate::scrollbar::{vbar, BarState, Metrics};
use crate::theme::Chrome;
use face::symbols::{Area, Ev, SymbolDlg, CELL_H, CELL_W, SPECIAL};
use gpui::{
    canvas, div, prelude::*, px, Context, DispatchPhase, Div, ElementId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Rgba, ScrollWheelEvent, SharedString, Stateful,
};
use std::rc::Rc;
use std::time::Instant;

/// The view that hosts the window
pub trait Host: Sized + 'static {
    fn sym_event(&mut self, ev: Ev, cx: &mut Context<Self>);
}

/// Everything the drawing needs besides the window state
pub struct Args<'a> {
    pub dlg: &'a SymbolDlg,
    /// The text of the code field, with the caret in it while it has the keys
    pub hex: String,
    pub hex_focus: bool,
    /// The filter typed in the open drop-down, with the caret in it
    pub filter: String,
    /// The families of the font combo, sorted
    pub fonts: &'a [String],
    pub c: &'a Chrome,
    pub us: f32,
    /// The bar of the grid keeps its state between frames
    pub bar: &'a Rc<BarState>,
}

/// The families the font combo lists: one entry per name, a regular face, sorted without case
pub fn font_names() -> Vec<String> {
    let mut v: Vec<String> = typeset::font::list().iter().filter(|f| f.regular).map(|f| f.name.clone()).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v.dedup();
    v
}

/// The cmap codes of a font by its name
pub fn codes_of(name: &str) -> Vec<u32> {
    typeset::font::resolve(name).map(|f| typeset::font::codepoints(f).to_vec()).unwrap_or_default()
}

/// The font the window starts with: the latest symbol's font, else Cambria Math, Asana-Math,
/// a font of the UI language (a Japanese machine rarely has Cambria Math), the first font
pub fn initial_font(recents: &[face::symbols::Recent], fonts: &[String]) -> String {
    if let Some(r) = recents.iter().find(|r| fonts.contains(&r.font)) {
        return r.font.clone();
    }
    let has = |n: &str| fonts.iter().any(|f| f == n);
    if crate::language() == "ja" {
        if let Some(f) = typeset::font::default_family("ja") {
            return f.name.clone();
        }
    }
    ["Cambria Math", "Asana-Math"].iter().find(|n| has(n)).map(|n| n.to_string()).or_else(|| fonts.first().cloned()).unwrap_or_default()
}

/// Milliseconds on a clock that only goes forward, for the double-click rule
pub fn now_ms() -> u64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The grey of a selected cell and of the pressed tab (`--border-preview-select`)
fn selected(c: &Chrome) -> Rgba {
    if c.dark { gpui::rgb(0x7D858C) } else { gpui::rgb(0x848484) }
}

/// The rows a drop-down shows at once
const MENU_ROWS: usize = 8;
const MENU_ROW_H: f32 = 22.0;
/// The part of the filter that hides rows: a name is kept when it contains the filter text
fn matches(name: &str, filter: &str) -> bool {
    let f: String = filter.chars().filter(|c| *c != '|').collect();
    f.is_empty() || name.to_lowercase().contains(&f.to_lowercase())
}

fn glyph_text(code: u32) -> SharedString {
    char::from_u32(code).map(|c| c.to_string()).unwrap_or_default().into()
}

fn label(c: &Chrome, us: f32, text: &str) -> Div {
    div().h(px(us * 14.0)).flex().items_center().text_size(px(us * 11.0)).text_color(c.text2).child(SharedString::from(text.to_string()))
}

/// The whole window: 448 × 458 px at the default size. The host places it.
pub fn window<V: Host>(a: &Args, cx: &mut Context<V>) -> Stateful<Div> {
    let (c, us, d) = (a.c, a.us, a.dlg);
    let c = *c;
    let ent = cx.entity();
    // While the title is held, the pointer is followed anywhere in the window
    let probe = canvas(
        |_, _, _| {},
        {
            let on = d.dragging();
            move |_, _, window, _| {
                if !on {
                    return;
                }
                let ent2 = ent.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let (x, y) = (f32::from(e.position.x), f32::from(e.position.y));
                    let held = e.pressed_button == Some(MouseButton::Left);
                    ent2.update(cx, |v, cx| {
                        v.sym_event(if held { Ev::DragTo(x, y) } else { Ev::DragEnd }, cx);
                        cx.notify();
                    });
                    window.refresh();
                });
                let ent3 = ent.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        ent3.update(cx, |v, cx| {
                            v.sym_event(Ev::DragEnd, cx);
                            cx.notify();
                        });
                    }
                });
            }
        },
    )
    .absolute()
    .size_full();

    let title = div()
        .id("sym-title")
        .h(px(us * 36.0))
        .px(px(us * 15.0))
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut V, e: &MouseDownEvent, _, cx| {
            v.sym_event(Ev::DragStart(f32::from(e.position.x), f32::from(e.position.y)), cx);
            cx.notify();
        }))
        .child(div().w(px(us * 20.0)))
        .child(
            div()
                .flex_1()
                .flex()
                .justify_center()
                .text_size(px(us * 12.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(c.text2)
                .child(SharedString::from(crate::t!("sym_title").to_string())),
        )
        .child(
            div()
                .id("sym-x")
                .w(px(us * 20.0))
                .h(px(us * 20.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.0))
                .cursor_pointer()
                .hover(move |s| s.bg(c.hover))
                .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut V, _, _, cx| {
                    cx.stop_propagation();
                    v.sym_event(Ev::Close, cx);
                    cx.notify();
                }))
                .child(glyph(Glyph::CrossThin, us * 20.0, Rgba {
                    r: c.icon.r * 0.7 + c.toolbar.r * 0.3,
                    g: c.icon.g * 0.7 + c.toolbar.g * 0.3,
                    b: c.icon.b * 0.7 + c.toolbar.b * 0.3,
                    a: 1.0,
                })),
        );

    let body = if d.special_tab { special_panel(a, cx) } else { symbols_panel(a, cx) };

    let btn = |id: &'static str, text: String, primary: bool, ev: Ev, cx: &mut Context<V>| {
        let (bg, hov) = (c.primary, c.primary_hover);
        let hover = c.hover;
        let b = div()
            .id(id)
            .h(px(us * 24.0))
            .min_w(px(us * 86.0))
            .px(px(us * 12.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.0))
            .text_size(px(us * 12.0))
            .font_weight(gpui::FontWeight::BOLD)
            .cursor_pointer()
            .child(SharedString::from(text));
        let b = if primary {
            b.bg(bg).text_color(gpui::white()).hover(move |s| s.bg(hov))
        } else {
            b.bg(c.toolbar).border_1().border_color(c.control_border).text_color(c.text).hover(move |s| s.bg(hover))
        };
        b.on_mouse_down(MouseButton::Left, cx.listener(move |v: &mut V, _, _, cx| {
            cx.stop_propagation();
            v.sym_event(ev.clone(), cx);
            cx.notify();
        }))
    };
    let footer = div()
        .pb(px(us * 15.0))
        .px(px(us * 15.0))
        .flex()
        .flex_row()
        .flex_none()
        .justify_center()
        .gap(px(us * 8.0))
        .child(btn("sym-insert", crate::t!("insert").to_string(), true, Ev::Insert, cx))
        .child(btn("sym-close", crate::t!("close").to_string(), false, Ev::Close, cx));

    div()
        .id("sym-window")
        .relative()
        .w(px(us * d.w))
        .h(px(us * d.h))
        .flex()
        .flex_col()
        .bg(c.toolbar)
        .border_1()
        .border_color(c.border)
        .rounded(px(8.0))
        .shadow_lg()
        .text_color(c.text)
        .overflow_hidden()
        // A press on the window itself closes an open drop-down and does not reach the editor
        .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut V, _, _, cx| {
            cx.stop_propagation();
            v.sym_event(Ev::FocusCode, cx);
            cx.notify();
        }))
        .child(probe)
        .child(title)
        .child(div().flex_1().min_h(px(0.0)).px(px(us * 15.0)).pt(px(us * 6.0)).relative().child(body))
        .child(footer)
}

/// The two grouped toggle buttons, `記号` and `特殊文字`
fn switcher<V: Host>(a: &Args, cx: &mut Context<V>) -> Div {
    let (c, us) = (*a.c, a.us);
    let one = |id: &'static str, text: String, on: bool, ev: Ev, cx: &mut Context<V>| {
        let hover = c.hover;
        let b = div()
            .id(id)
            .h(px(us * 22.0))
            .px(px(us * 12.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(us * 11.0))
            .cursor_pointer()
            .border_1()
            .border_color(c.control_border)
            .child(SharedString::from(text));
        let b = if on {
            b.bg(selected(&c)).text_color(gpui::white()).font_weight(gpui::FontWeight::BOLD)
        } else {
            b.bg(c.toolbar).text_color(c.text).hover(move |s| s.bg(hover))
        };
        b.on_mouse_down(MouseButton::Left, cx.listener(move |v: &mut V, _, _, cx| {
            cx.stop_propagation();
            v.sym_event(ev.clone(), cx);
            cx.notify();
        }))
    };
    div()
        .mb(px(us * 16.0))
        .flex()
        .flex_row()
        .child(one("sym-tab-sym", crate::t!("sym_symbols").to_string(), !a.dlg.special_tab, Ev::Tab(false), cx).rounded_l(px(3.0)))
        .child(one("sym-tab-sp", crate::t!("sym_special").to_string(), a.dlg.special_tab, Ev::Tab(true), cx).rounded_r(px(3.0)))
}

fn symbols_panel<V: Host>(a: &Args, cx: &mut Context<V>) -> Div {
    let (c, us, d) = (*a.c, a.us, a.dlg);
    let (cols, rows) = (d.cols(), d.rows());
    let grid_h = face::symbols::grid_height(d.h, true);

    // Font and range
    let font_combo = crate::controls::combo("sym-font", d.font.clone(), d.menu == 1, true, &c, us, cx, |v: &mut V, cx| v.sym_event(Ev::OpenMenu(1), cx));
    let range_name = d
        .glyphs
        .blocks()
        .get(d.range_slot())
        .map(|&(b, _)| face::unicode_blocks::BLOCKS[b].2)
        .unwrap_or("");
    let range_combo = crate::controls::combo("sym-range", range_name.to_string(), d.menu == 2, true, &c, us, cx, |v: &mut V, cx| v.sym_event(Ev::OpenMenu(2), cx));
    let half = |lab: &str, combo: Stateful<Div>, menu: Option<Div>, left: bool| {
        div()
            .flex_1()
            .min_w(px(0.0))
            .relative()
            .when(left, |x| x.pr(px(us * 5.0)))
            .when(!left, |x| x.pl(px(us * 5.0)))
            .child(label(&c, us, lab))
            .child(combo)
            .children(menu)
    };
    let fonts_menu = (d.menu == 1).then(|| {
        let names: Vec<(String, Ev)> =
            a.fonts.iter().filter(|n| matches(n, &d.menu_filter)).map(|n| (n.clone(), Ev::PickFont(n.clone()))).collect();
        menu(a, names, Some(d.font.as_str()), cx)
    });
    let range_menu = (d.menu == 2).then(|| {
        let names: Vec<(String, Ev)> = d
            .glyphs
            .blocks()
            .iter()
            .enumerate()
            .map(|(i, &(b, _))| (face::unicode_blocks::BLOCKS[b].2.to_string(), Ev::PickRange(i)))
            .filter(|(n, _)| matches(n, &d.menu_filter))
            .collect();
        menu(a, names, Some(range_name), cx)
    });
    let combos = div()
        .flex()
        .flex_row()
        .pb(px(us * 8.0))
        .child(half(&crate::t!("sym_font"), font_combo, fonts_menu, true))
        .child(half(&crate::t!("sym_range"), range_combo, range_menu, false));

    // The grid
    let mut grid = div()
        .id("sym-grid")
        .relative()
        .w_full()
        .h(px(us * grid_h))
        .flex_none()
        .flex()
        .flex_col()
        .overflow_hidden()
        .border_1()
        .border_color(c.control_border)
        .bg(c.toolbar)
        .on_scroll_wheel(cx.listener(|v: &mut V, e: &ScrollWheelEvent, _, cx| {
            let (_, dy) = crate::scrollbar::wheel(e, 1.0);
            if dy != 0.0 {
                v.sym_event(Ev::ScrollRows(if dy > 0.0 { 1 } else { -1 }), cx);
                cx.notify();
            }
        }));
    for r in d.top..d.top + rows {
        let mut row = div().flex().flex_row().flex_none();
        for col in 0..cols {
            let i = r * cols + col;
            let code = d.glyphs.code(i);
            let on = d.sel == Some(i) && !d.in_recent && code.is_some();
            row = row.child(cell(&c, us, format!("sym-c{col}-{}", r - d.top), code, &d.font, on, i, Area::Grid, cx));
        }
        grid = grid.child(row);
    }
    let total = d.total_rows(cols) as f32 * CELL_H;
    let bar = vbar(
        "sym-bar",
        a.bar,
        Metrics { content: total, view: rows as f32 * CELL_H, offset: d.top as f32 * CELL_H, step: CELL_H },
        &c,
        us,
        cx,
        |v: &mut V, off, cx| v.sym_event(Ev::ScrollTo((off / CELL_H).round() as usize), cx),
    );
    grid = grid.child(div().absolute().top(px(0.0)).right(px(0.0)).h(px(us * (grid_h - 2.0))).child(bar));

    // The recent row
    let mut recent = div()
        .id("sym-recent")
        .w_full()
        .h(px(us * 32.0))
        .flex()
        .flex_row()
        .overflow_hidden()
        .border_1()
        .border_color(c.control_border);
    for col in 0..cols {
        let r = d.recents.get(col);
        let on = d.in_recent && d.recent_sel == Some(col) && r.is_some();
        recent = recent.child(cell(&c, us, format!("sym-r{col}"), r.map(|r| r.code), r.map(|r| r.font.as_str()).unwrap_or(""), on, col, Area::Recent, cx).h(px(us * 31.0)).text_size(px(us * 20.0)));
    }

    // The code field and the name of the font
    let code_row = div()
        .flex()
        .flex_row()
        .items_center()
        .child(
            div().flex_1().min_w(px(0.0)).pr(px(us * 5.0)).child(
                crate::controls::field(a.hex.clone(), a.hex_focus && d.menu == 0, true, &c, us)
                    .id("sym-code")
                    .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut V, _, _, cx| {
                        cx.stop_propagation();
                        v.sym_event(Ev::FocusCode, cx);
                        cx.notify();
                    })),
            ),
        )
        .child(
            div().flex_1().min_w(px(0.0)).pl(px(us * 5.0)).child(
                div().max_w(px(us * 160.0)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(us * 11.0)).text_color(c.text).child(SharedString::from(d.font.clone())),
            ),
        );

    div()
        .flex()
        .flex_col()
        .child(switcher(a, cx))
        .child(combos)
        .child(grid)
        .child(div().pt(px(us * 16.0)).pb(px(us * 16.0)).flex().flex_col().child(label(&c, us, &crate::t!("sym_recent"))).child(recent))
        .child(div().flex().flex_row().child(div().flex_1().pr(px(us * 5.0)).child(label(&c, us, &crate::t!("sym_code")))).child(div().flex_1()))
        .child(code_row)
}

#[allow(clippy::too_many_arguments)]
fn cell<V: Host>(c: &Chrome, us: f32, id: String, code: Option<u32>, font: &str, on: bool, index: usize, area: Area, cx: &mut Context<V>) -> Stateful<Div> {
    let b = div()
        .id(ElementId::Name(id.into()))
        .w(px(us * CELL_W))
        .h(px(us * CELL_H))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .border_r_1()
        .border_b_1()
        .border_color(c.control_border)
        .text_size(px(us * 22.0))
        .when(!font.is_empty(), |d| d.font_family(SharedString::from(font.to_string())))
        .when(on, |d| d.bg(selected(c)).text_color(gpui::white()))
        .when(!on, |d| d.bg(c.toolbar).text_color(c.text));
    let b = match code {
        Some(cp) => b.child(glyph_text(cp)),
        None => b,
    };
    if code.is_none() {
        return b;
    }
    b.on_mouse_down(MouseButton::Left, cx.listener(move |v: &mut V, _, _, cx| {
        cx.stop_propagation();
        v.sym_event(Ev::Cell(area, index, now_ms()), cx);
        cx.notify();
    }))
}

/// An open drop-down under its combo: the search box and the rows (8 at a time, the wheel moves)
fn menu<V: Host>(a: &Args, items: Vec<(String, Ev)>, current: Option<&str>, cx: &mut Context<V>) -> Div {
    let (c, us, d) = (*a.c, a.us, a.dlg);
    let top = d.menu_top.min(items.len().saturating_sub(MENU_ROWS));
    let mut list = div()
        .absolute()
        .top(px(us * 36.0))
        .left(px(0.0))
        .right(px(0.0))
        .flex()
        .flex_col()
        .bg(c.toolbar)
        .border_1()
        .border_color(c.control_border)
        .rounded(px(4.0))
        .shadow_md()
        .text_size(px(us * 11.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(cx.listener(|v: &mut V, e: &ScrollWheelEvent, _, cx| {
            let (_, dy) = crate::scrollbar::wheel(e, 1.0);
            if dy != 0.0 {
                v.sym_event(Ev::MenuScroll(if dy > 0.0 { 1 } else { -1 }), cx);
                cx.notify();
            }
        }))
        .child(
            div().h(px(us * MENU_ROW_H)).px(px(us * 6.0)).flex().items_center().border_b_1().border_color(c.divider)
                .text_color(c.text)
                .child(SharedString::from(a.filter.clone())),
        );
    for (n, (name, ev)) in items.iter().enumerate().skip(top).take(MENU_ROWS) {
        let on = current == Some(name.as_str());
        let hover = c.hover;
        let ev = ev.clone();
        list = list.child(
            div()
                .id(ElementId::Name(format!("sym-menu-{n}").into()))
                .h(px(us * MENU_ROW_H))
                .px(px(us * 6.0))
                .flex()
                .items_center()
                .flex_none()
                .overflow_hidden()
                .whitespace_nowrap()
                .cursor_pointer()
                .when(on, |x| x.bg(selected(&c)).text_color(gpui::white()))
                .when(!on, |x| x.hover(move |s| s.bg(hover)))
                .child(SharedString::from(name.clone()))
                .on_mouse_down(MouseButton::Left, cx.listener(move |v: &mut V, _, _, cx| {
                    cx.stop_propagation();
                    v.sym_event(ev.clone(), cx);
                    cx.notify();
                })),
        );
    }
    if items.is_empty() {
        list = list.child(div().h(px(us * MENU_ROW_H)).px(px(us * 6.0)).flex().items_center().text_color(c.text3).child(SharedString::from(crate::t!("no_matches").to_string())));
    }
    list
}

fn special_panel<V: Host>(a: &Args, cx: &mut Context<V>) -> Div {
    let (c, us, d) = (*a.c, a.us, a.dlg);
    let head = div()
        .flex()
        .flex_row()
        .h(px(us * 18.0))
        .items_center()
        .text_size(px(us * 11.0))
        .text_color(c.text2)
        .child(div().flex_1().child(SharedString::from(crate::t!("sym_char").to_string())))
        .when(d.shortcuts, |x| x.child(div().w(px(us * 112.0)).child(SharedString::from(crate::t!("sym_shortcut").to_string()))));
    let list_h = d.h - 157.0;
    let mut list = div()
        .id("sym-special")
        .w_full()
        .h(px(us * list_h))
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_scroll_wheel(cx.listener(|v: &mut V, e: &ScrollWheelEvent, _, cx| {
            let (_, dy) = crate::scrollbar::wheel(e, 1.0);
            if dy != 0.0 {
                v.sym_event(Ev::MenuScroll(if dy > 0.0 { 1 } else { -1 }), cx);
                cx.notify();
            }
        }));
    for (i, sp) in SPECIAL.iter().enumerate().skip(d.special_top) {
        let on = d.special_sel == i;
        let hover = c.hover;
        let row = div()
            .id(ElementId::Name(format!("sym-sp{i}").into()))
            .h(px(us * 22.0))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .text_size(px(us * 11.0))
            .cursor_pointer()
            .when(on, |x| x.bg(selected(&c)).text_color(gpui::white()).font_weight(gpui::FontWeight::BOLD))
            .when(!on, |x| x.text_color(c.text).hover(move |s| s.bg(hover)))
            .child(div().w(px(us * 70.0)).flex().justify_center().child(SharedString::from(sp.shown)))
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().child(SharedString::from(crate::tr(sp.label).to_string())))
            .when(d.shortcuts, |x| x.child(div().w(px(us * 112.0)).overflow_hidden().whitespace_nowrap().child(SharedString::from(sp.shortcut))))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v: &mut V, _, _, cx| {
                cx.stop_propagation();
                v.sym_event(Ev::Special(i, now_ms()), cx);
                cx.notify();
            }));
        list = list.child(row);
    }
    div().flex().flex_col().child(switcher(a, cx)).child(head).child(list)
}

struct Tip(SharedString, f32);

impl gpui::Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::theme::tooltip(self.0.clone(), self.1)
    }
}

/// The menu under the ribbon button (`btnInsertSymbol`): the quick symbols as a picker of
/// 5 columns of 20 px cells with 4 + 6 px around each (158 px wide), a separator and the item
/// `More symbols`. A cell is drawn in its own font and its tip is the code. Pressing one gives
/// [`Ev::Quick`], the last item gives [`Ev::More`].
pub fn quick_menu<V: Host>(quick: &[face::symbols::Recent], c: &Chrome, us: f32, cx: &mut Context<V>) -> Stateful<Div> {
    let c = *c;
    let mut grid = div().w(px(us * 158.0)).flex().flex_row().flex_wrap().pl(px(us * 3.0));
    for (i, r) in quick.iter().enumerate().take(face::symbols::MAX_QUICK) {
        let hover = c.hover;
        let tip: SharedString = crate::tf!("sym_tip", face::symbols::code_text(r.code)).into();
        grid = grid.child(
            div()
                .id(ElementId::Name(format!("sym-q{i}").into()))
                .mx(px(us * 5.0))
                .my(px(us * 4.0))
                .w(px(us * 20.0))
                .h(px(us * 20.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(us * 14.0))
                .text_color(c.text)
                .cursor_pointer()
                .when(!r.font.is_empty(), |d| d.font_family(SharedString::from(r.font.clone())))
                .hover(move |s| s.bg(hover))
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone(), us)).into())
                .child(glyph_text(r.code))
                .on_mouse_down(MouseButton::Left, cx.listener(move |v: &mut V, _, _, cx| {
                    cx.stop_propagation();
                    v.sym_event(Ev::Quick(i), cx);
                    cx.notify();
                })),
        );
    }
    let hover = c.hover;
    div()
        .id("sym-quick-menu")
        .flex()
        .flex_col()
        .py(px(us * 4.0))
        .bg(c.toolbar)
        .border_1()
        .border_color(c.border)
        .rounded(px(4.0))
        .shadow_md()
        .text_size(px(us * 11.0))
        .text_color(c.text)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(grid)
        .child(div().h(px(1.0)).my(px(us * 4.0)).bg(c.divider))
        .child(
            div()
                .id("sym-more")
                .h(px(us * 24.0))
                .px(px(us * 12.0))
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(SharedString::from(crate::t!("more_symbols").to_string()))
                .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut V, _, _, cx| {
                    cx.stop_propagation();
                    v.sym_event(Ev::More, cx);
                    cx.notify();
                })),
        )
}

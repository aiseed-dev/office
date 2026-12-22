//! **リボンから開く一覧を描く**(DESIGN「リボンのドロップダウンを1つの
//! 仕組みにする」の手順1。2026-08-20)。
//!
//! 表の画面には約40種類の一覧が1つの仕組みで載っていて、押したボタンの
//! 真下に出る・打つと絞れる・↑↓/Enter/Esc が効く、まで揃っています。
//! 文章の画面の4つ(書体・大きさ・段落スタイル・記号)も乗りました
//! (2026-08-21。記号はセルの並び — `Place::grid`)。
//!
//! *ここは描くところだけ*です。どこに出すか(`face::combo` の `pop_under`
//! など)と、開いているか・選択・絞り込みの字は**呼ぶ側が持ちます**。
//! 表の画面の持ち方をそのまま共通の形にしました。
//!
//! **タブの行(`ui::tabrow`)と同じやり方です。** 写しを作らず、描く所を
//! 1つにして両方から呼びます。

use gpui::{div, prelude::*, px, Div, Rgba, SharedString, Stateful};

/// `RRGGBB` を色に。**ここだけで使います** — `ui` は `ops` に依らない決めなので、
/// `ops::hex` は借りずに自分で読みます
fn colour(s: &str) -> Rgba {
    let b = s.as_bytes();
    let n = |i: usize| -> f32 {
        if b.len() < i * 2 + 2 {
            return 0.0;
        }
        u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap_or(0) as f32 / 255.0
    };
    Rgba { r: n(0), g: n(1), b: n(2), a: 1.0 }
}

/// The scroll state of one open list, kept by the caller so that the arrow keys can bring the
/// selected row into view (the wheel scrolls without it). `reset` goes back to the top; call it
/// while no list is open so that the next list starts at its top.
#[derive(Default)]
pub struct Scroll {
    handle: gpui::ScrollHandle,
    last_sel: std::cell::Cell<Option<usize>>,
}

impl Scroll {
    pub fn reset(&self) {
        self.handle.set_offset(gpui::point(px(0.0), px(0.0)));
        self.last_sel.set(None);
    }
}

/// 一覧の色と大きさ。**画面のテーマから受け取ります**(ここでは決めない)。
pub struct Look {
    /// 一覧の地
    pub bg: Rgba,
    /// 枠と区切りの線
    pub border: Rgba,
    /// ふつうの字
    pub fg: Rgba,
    /// 添えの字(案内・「一覧にありません」)
    pub dim: Rgba,
    /// **絞り込みの欄の、まだ何も打っていないときの字。**
    /// `dim` より薄くします — 打った字と見分けるためで、同じ濃さだと
    /// 「もう何か入っている」ように見えます
    pub ghost: Rgba,
    /// 乗ったとき・選んでいる項の地
    pub hover: Rgba,
    /// 題と「→」の字
    pub accent: Rgba,
    /// 画面の拡大率(表は `us` を掛ける。文章は 1.0)
    pub scale: f32,
}

/// どこに、どれだけの大きさで出すか。**計算は `face::combo` の持ち場**で、
/// ここは受け取った値のとおりに置くだけです。
pub struct Place {
    /// 窓の左からの距離
    pub x: f32,
    /// 上に開くなら窓の下端から、下に開くなら上端からの距離
    pub at: f32,
    /// 上に開くか
    pub up: bool,
    /// 高さの上限(あふれは中で送ります — 数で切り捨てない)
    pub max_h: f32,
    /// 幅。`Fixed` はセルから開いた一覧(その列に合わせる)、
    /// `Range` はリボンから開いた一覧(中身に合わせる)
    pub width: Width,
    /// **セルの並びで出す**(記号などのパレット。手順4 の最初の一歩)。
    /// 値はセルの一辺(倍率を掛ける前)。`None` なら今までどおり縦の一覧。
    /// セルは見出しの字をそのまま真ん中に置き、絞り込み・色見本・書体の
    /// 細工は使いません(それが要る一覧は縦のままにします)
    pub grid: Option<f32>,
}

/// 一覧の幅の決め方。
pub enum Width {
    /// 決め打ち(セルから開いた一覧は、その列の幅に合わせます)
    Fixed(f32),
    /// 下限と上限(リボンから開いた一覧は中身に合わせます。書体名は長いので
    /// 狭いと読めず、大きさの一覧は広いと間が抜けます)
    Range(f32, f32),
}

/// 項1つの飾り。**呼ぶ側がクロージャで決めます** — 色の一覧は見本の四角、
/// 書体の一覧はその書体で、という細工がアプリごとにあるためです。
#[derive(Default)]
pub struct Deco {
    /// 色見本。`Some(None)` は「色なし」の四角(白)
    pub swatch: Option<Option<String>>,
    /// この項をこの書体で描く(書体の一覧)。空の文字列は、書体の一覧の行で、
    /// 名前を描けない書体のためにアプリ本来の書体のままにする印
    pub font: Option<String>,
}

/// **一覧を描く。**
///
/// `items` は `(鍵, 見出し)` の組です。**引き当ては鍵**(日本語のまま)で、
/// 画面に出すのは見出しです — 見た目で照合すると、日本語以外で壊れます。
///
/// `filter` は絞り込みの欄に出す字です。`None` なら欄を出しません。
/// カーソルの「|」は呼ぶ側が差した状態で渡します。
///
/// 押したときは `on_pick` を鍵つきで呼びます。閉じるのも呼ぶ側の仕事です
/// (閉じ方がアプリごとに違うため)。
#[allow(clippy::too_many_arguments)]
pub fn panel<V: gpui::Render>(
    look: &Look,
    place: Option<&Place>,
    note: Option<SharedString>,
    filter: Option<(String, bool)>,
    items: &[(String, String)],
    sel: usize,
    deco: impl Fn(&str) -> Deco,
    cx: &mut gpui::Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut gpui::Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    panel_arrows(look, place, note, filter, items, sel, deco, &[], cx, on_pick)
}

/// `panel` where the rows with the keys in `arrows` end with a submenu arrow (the entry opens
/// another list, as Euro-Office's "Tab color").
#[allow(clippy::too_many_arguments)]
pub fn panel_arrows<V: gpui::Render>(
    look: &Look,
    place: Option<&Place>,
    note: Option<SharedString>,
    filter: Option<(String, bool)>,
    items: &[(String, String)],
    sel: usize,
    deco: impl Fn(&str) -> Deco,
    arrows: &[&str],
    cx: &mut gpui::Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut gpui::Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    panel_icons(look, place, note, filter, items, sel, deco, arrows, |_| None, cx, on_pick)
}

/// `panel_arrows` where `icon(key)` may name an icon of the ribbon's set that is drawn at the
/// left of the row (Euro-Office's list of text orientations). `Deco` has no icon field so that
/// the callers that build it with a struct literal keep compiling.
#[allow(clippy::too_many_arguments)]
pub fn panel_icons<V: gpui::Render>(
    look: &Look,
    place: Option<&Place>,
    note: Option<SharedString>,
    filter: Option<(String, bool)>,
    items: &[(String, String)],
    sel: usize,
    deco: impl Fn(&str) -> Deco,
    arrows: &[&str],
    icon: impl Fn(&str) -> Option<&'static str>,
    cx: &mut gpui::Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut gpui::Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    panel_marks(look, place, note, filter, items, sel, deco, arrows, icon, &[], &[], cx, on_pick)
}

/// `panel_marks` that keeps the selected row in view when `sel` changes (the arrow keys). The rows
/// whose keys are in `disabled` are drawn dimmed and do nothing when pressed (Euro-Office greys
/// the entries that do not apply).
#[allow(clippy::too_many_arguments)]
pub fn panel_marks_scroll<V: gpui::Render>(
    look: &Look,
    place: Option<&Place>,
    note: Option<SharedString>,
    filter: Option<(String, bool)>,
    items: &[(String, String)],
    sel: usize,
    deco: impl Fn(&str) -> Deco,
    arrows: &[&str],
    icon: impl Fn(&str) -> Option<&'static str>,
    checked: &[&str],
    separators: &[&str],
    disabled: &[&str],
    scroll: &Scroll,
    cx: &mut gpui::Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut gpui::Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    panel_inner(look, place, note, filter, items, sel, deco, arrows, icon, checked, separators, disabled, Some(scroll), cx, on_pick)
}

/// `panel_icons` with Euro-Office's marks: the rows whose keys are in `checked` show a check mark
/// at the left (the current value), the rows in `separators` have a separator line above them
/// (the "custom" entry). A label with a line break is drawn as two lines: the name and, dimmed
/// under it, the detail (the paper size, the four margins).
#[allow(clippy::too_many_arguments)]
pub fn panel_marks<V: gpui::Render>(
    look: &Look,
    place: Option<&Place>,
    note: Option<SharedString>,
    filter: Option<(String, bool)>,
    items: &[(String, String)],
    sel: usize,
    deco: impl Fn(&str) -> Deco,
    arrows: &[&str],
    icon: impl Fn(&str) -> Option<&'static str>,
    checked: &[&str],
    separators: &[&str],
    cx: &mut gpui::Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut gpui::Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    panel_inner(look, place, note, filter, items, sel, deco, arrows, icon, checked, separators, &[], None, cx, on_pick)
}

#[allow(clippy::too_many_arguments)]
fn panel_inner<V: gpui::Render>(
    look: &Look,
    place: Option<&Place>,
    note: Option<SharedString>,
    filter: Option<(String, bool)>,
    items: &[(String, String)],
    sel: usize,
    deco: impl Fn(&str) -> Deco,
    arrows: &[&str],
    icon: impl Fn(&str) -> Option<&'static str>,
    checked: &[&str],
    separators: &[&str],
    disabled: &[&str],
    scroll: Option<&Scroll>,
    cx: &mut gpui::Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut gpui::Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let s = look.scale;
    let mut p = div().id("pick-list");
    // **`None` は流れの中に置きます。** 小窓の中のドロップダウンは、
    // 開くと下に伸びる形です。浮かせると小窓の縁で切れます
    match place {
        Some(pl) => {
            p = p.absolute().left(px(pl.x));
            // 上に開くときは**下辺を開く元に合わせます**(中身が短くても
            // 隙間を空けない)ので bottom で置きます。下に開くときは top です
            p = if pl.up { p.bottom(px(pl.at)) } else { p.top(px(pl.at)) };
            p = match pl.width {
                Width::Fixed(w) => p.w(px(w)),
                Width::Range(lo, hi) => p.min_w(px(lo)).max_w(px(hi)),
            };
            p = p.max_h(px(pl.max_h.max(160.0)));
        }
        None => p = p.w_full(),
    }
    let mut p = p
        .overflow_y_scroll()
        // The same panel as ui::menu: 8 px corners, 5 px above and below the rows
        .py(px(s * crate::menu::size::PAD_Y))
        .rounded(px(s * crate::menu::size::RADIUS))
        .bg(look.bg)
        .border_1()
        .border_color(look.border)
        .shadow_lg()
        // 一覧の中を押しても、下の画面には届かせません
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        // The wheel scrolls the list only; it never reaches the page under an open list
        .occlude();

    // 題(いま何を選んでいるか)。ピボットの段の案内など
    let mut head = 0usize; // children of `p` before the rows (the scroll target index)
    if let Some(note) = note {
        head += 1;
        p = p.child(
            div()
                .px_2()
                .py_1()
                .mb_0p5()
                .border_b_1()
                .border_color(look.border)
                .text_size(px(s * 11.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(look.accent)
                // **折り返します。** 1行に押し込むと、幅を越えた案内が
                // 黙って切れます(2026-08-13 実機で見た)
                .child(note),
        );
    }

    // 絞り込みつきの一覧は、頭に検索欄を出します(打鍵はここへ流れます)
    if let Some((text, empty)) = &filter {
        head += 1;
        p = p.child(
            div()
                .px_2()
                .py_1()
                .mb_0p5()
                .border_1()
                .border_color(look.border)
                .rounded_sm()
                .text_size(px(s * 12.0))
                .text_color(if *empty { look.ghost } else { look.fg })
                .whitespace_nowrap()
                .overflow_hidden()
                .child(SharedString::from(if *empty {
                    crate::t!("type_filter_2").to_string()
                } else {
                    text.clone()
                })),
        );
    }
    if items.is_empty() && filter.is_some() {
        head += 1;
        p = p.child(
            div()
                .px_2()
                .py_1()
                .text_size(px(s * 12.0))
                .text_color(look.dim)
                .child(crate::t!("not_list_press_enter")),
        );
    }

    // セルの並び(パレット)か、縦の一覧か。同じ器で並べ方だけ変えます
    let grid = place.and_then(|pl| pl.grid);
    let any_check = grid.is_none() && items.iter().any(|(k, _)| checked.contains(&k.as_str()));
    let mut list = div().flex().flex_row().flex_wrap().gap_1();
    // The rows of a vertical list are children of the scrolling panel itself, so that
    // `ScrollHandle::scroll_to_item` can address them
    let mut rows: Vec<gpui::AnyElement> = Vec::new();
    // Whether the rows are font names, which are all 28 px high (see below)
    let mut font_rows = false;
    for (i, (key, label)) in items.iter().enumerate() {
        let on = i == sel; // ↑↓ の選択(絞り込み後の並びの添字)
        if let Some(g) = grid {
            let hover = look.hover;
            let key = key.clone();
            let on_pick = on_pick.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("pk{i}")))
                    .w(px(s * g))
                    .h(px(s * g))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(s * 15.0))
                    .text_color(look.fg)
                    .hover(move |st| st.bg(hover))
                    .when(on, |st| st.bg(look.hover))
                    .child(SharedString::from(label.clone()))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            cx.stop_propagation();
                            on_pick(v, &key, cx);
                            cx.notify();
                        }),
                    ),
            );
            continue;
        }
        let d = deco(key);
        font_rows |= d.font.is_some();
        // 「→ 」は次の段へ進むボタン — 並びの項目と見分けます
        let advance = key.starts_with("→ ");
        let (hover, border) = (look.hover, look.border);
        let mut row = div()
            .id(SharedString::from(format!("pk{i}")))
            // A row is a ui::menu row: 26 px high, 20 px at the sides, the 11 px text. A row of a
            // list of font names is 28 px high, the height of Euro-Office's font thumbnails
            .when(d.font.is_none(), |r| r.min_h(px(s * crate::menu::size::ITEM_H)))
            .when(d.font.is_some(), |r| r.h(px(s * 28.0)))
            .px(px(s * crate::menu::size::PAD_X))
            .cursor_pointer()
            .hover(move |st| st.bg(hover))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            // A list of font names draws each name in its own face at 14 pt (18.67 px), as the
            // thumbnails of Euro-Office's list measure
            .text_size(px(s * if d.font.is_some() { 18.67 } else { crate::menu::size::TEXT }))
            // 選んでいる項は下地の色で示します(↑↓・Enter の相手が目で分かる)
            .when(on, |st| st.bg(look.hover))
            .text_color(if advance { look.accent } else { look.fg })
            .when(advance, |st| {
                st.font_weight(gpui::FontWeight::BOLD).border_t_1().border_color(border).mt_0p5()
            })
            .when(separators.contains(&key.as_str()), |st| st.border_t_1().border_color(border).mt_0p5())
            .when(any_check, |st| st.child(
                div().w(px(s * 12.0)).flex_none().when(checked.contains(&key.as_str()), |q| q.child(
                    crate::glyph::glyph(crate::glyph::Glyph::Check, s * 11.0, look.fg)))))
            .whitespace_nowrap()
            .overflow_hidden()
            .children(icon(key).map(|name| {
                if crate::icon_has_colour(name) {
                    // An icon with accents is a picture; the folder follows the list's ground
                    let dark = look.bg.r + look.bg.g + look.bg.b < 1.5;
                    let dir = if dark { "cd" } else { "cl" };
                    gpui::img(SharedString::from(format!("icons/{dir}/{name}.svg")))
                        .size(px(s * 20.0))
                        .flex_none()
                        .into_any_element()
                } else {
                    gpui::svg()
                        .path(SharedString::from(format!("icons/{name}.svg")))
                        .size(px(s * 20.0))
                        .flex_none()
                        .text_color(look.fg)
                        .into_any_element()
                }
            }))
            .children(d.swatch.map(|hx| {
                let q = div().w(px(14.0)).h(px(14.0)).rounded_sm().border_1().border_color(border);
                match hx {
                    Some(h) => q.bg(colour(&h)),
                    None => q.bg(gpui::white()),
                }
            }));
        let arrow = arrows.contains(&key.as_str());
        let arrow_colour = look.dim;
        if let Some(f) = d.font.filter(|f| !f.is_empty()) {
            row = row.font_family(SharedString::from(f));
        }
        let key = key.clone();
        let on_pick = on_pick.clone();
        // A label with a line break is two lines: the name, then the detail (size, margins) in the same size, as Euro-Office's
        let body = if label.contains('\n') {
            let mut lines = label.split('\n');
            let line = |t: &str| div().h(px(s * 16.0)).flex().items_center().child(SharedString::from(t.to_string()));
            let mut col = div().flex().flex_col().py(px(s * 5.0)).child(
                line(lines.next().unwrap_or("")).font_weight(gpui::FontWeight::BOLD));
            // A detail line with a tab is two columns, as Euro-Office's margin entries are: the
            // first column is as wide as its longest line plus 20 px
            let details: Vec<&str> = lines.collect();
            if details.iter().any(|l| l.contains('\t')) {
                let (mut a, mut b) = (div().flex().flex_col().min_w(px(s * 80.0)).mr(px(s * 20.0)), div().flex().flex_col());
                for l in details {
                    let (x, y) = l.split_once('\t').unwrap_or((l, ""));
                    a = a.child(line(x));
                    b = b.child(line(y));
                }
                col = col.child(div().flex().flex_row().text_color(look.fg).child(a).child(b));
            } else {
                for l in details {
                    col = col.child(line(l).text_color(look.fg));
                }
            }
            col.into_any_element()
        } else {
            SharedString::from(label.clone()).into_any_element()
        };
        if disabled.contains(&key.as_str()) {
            rows.push(row.child(body)
                .opacity(0.4)
                .cursor_default()
                .when(arrow, |r| r.justify_between().child(
                    crate::glyph::glyph(crate::glyph::Glyph::Right, s * 10.0, arrow_colour)))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .into_any_element());
            continue;
        }
        rows.push(row.child(body)
            .when(arrow, |r| r.justify_between().child(
                crate::glyph::glyph(crate::glyph::Glyph::Right, s * 10.0, arrow_colour)))
            .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                on_pick(v, &key, cx);
                cx.notify();
            }),
        ).into_any_element());
    }
    if let Some(sc) = scroll {
        p = p.track_scroll(&sc.handle);
        // `usize::MAX` means no row is selected (a list opened by the mouse): nothing to scroll to
        if grid.is_none() && sel == usize::MAX && sc.last_sel.get() != Some(sel) {
            // A list with no row marked opens at its top
            sc.handle.set_offset(gpui::point(px(0.0), px(0.0)));
            sc.last_sel.set(Some(sel));
        }
        if grid.is_none() && sel != usize::MAX && sc.last_sel.get() != Some(sel) {
            // A change of the selection (the arrow keys) scrolls the row into view
            sc.handle.scroll_to_item(head + sel);
            // `scroll_to_item` needs the rows laid out once and is dropped at the first frame of a
            // list that has just opened. The rows of a list of font names are all the same height,
            // so the offset is set directly: the current row stands as the fourth of the list
            if font_rows {
                let y = (sel as f32 - 3.0).max(0.0) * 28.0 * s;
                sc.handle.set_offset(gpui::point(px(0.0), px(-y)));
            }
            sc.last_sel.set(Some(sel));
        }
    }
    if grid.is_some() {
        p.child(list)
    } else {
        p.children(rows)
    }
}

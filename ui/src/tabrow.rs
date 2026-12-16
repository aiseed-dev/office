//! **リボンのタブの行 — 文章と表で1本**(統合の段6の後半。2026-08-19
//! 発注者「タブの行だけ移すようにして」)。
//!
//! 並び(15段)・灰色・選んだ印・点検用の場所の控え・押した後の流れを、
//! ここ1本で持ちます。前は writer と calc が同じ行を別々に描いていて
//! (約142行と約201行)、写しがずれる型でした。
//!
//! *描く位置は編集画面の中のままです。* タブの行はすぐ下のボタンの並びと
//! 隣り合っていないと意味が取れず、間にファイル名の行を挟めないためです。
//! 動かしたのは「どう描くか・押すと何が起きるか」の持ち主です。
//! 段の選びが画面をまたいで残る仕組みは aiseed-office が持ち回ります(済)。
//! ファイルの入口の付け替え(段8)は、この行の上で行います。

use crate::tabs;
use gpui::{div, prelude::*, px, Context, Div, Rgba, SharedString};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// どちらの画面の行か(揃えた並びのどちらの列で段番号を引くか)。
#[derive(Clone, Copy)]
pub enum Side {
    Doc,
    Sheet,
}

/// 色。**画面のテーマから受け取ります**(ここでは決めない — 文章は青、
/// 表は緑という違いは画面の物です)。
pub struct Look {
    pub row_bg: Rgba,
    /// Fill of the selected tab (Euro-Office: the same as the ribbon card, rounded at the top)
    pub tab_on_bg: Rgba,
    pub grey: Rgba,
    pub on_fg: Rgba,
    pub idle_fg: Rgba,
    pub hover_fg: Rgba,
    pub find_fg: Rgba,
    /// 文脈タブ(ピボットなど)。使わない画面は他の欄と同じ値でよい
    pub ctx_fg: Rgba,
    pub ctx_bg: Rgba,
}

/// 点検の道具のための場所の控え(`@tab<番号>` で入る)。
pub type Boxes = Rc<RefCell<HashMap<&'static str, (f32, f32, f32, f32)>>>;

/// タブの行を組む。
///
/// `hidden` は文脈タブ(まだ出さない段)、`ctx_tab` は色を付ける段、
/// `hint` は Alt のキーヒントの札です。使わない画面は偽・None を返す
/// だけの物を渡してください。
#[allow(clippy::too_many_arguments)]
pub fn build<V: 'static>(
    cx: &mut Context<V>,
    side: Side,
    current: usize,
    scale: f32,
    disabled: bool,
    look: Look,
    boxes: Boxes,
    hidden: impl Fn(usize) -> bool,
    ctx_tab: impl Fn(usize) -> bool,
    hint: impl Fn(usize) -> Option<String>,
    on_pick: impl Fn(&mut V, usize, &mut Context<V>) + Copy + 'static,
    on_find: impl Fn(&mut V, &mut Context<V>) + Copy + 'static,
) -> Div {
    build_with(cx, side, current, scale, disabled, look, boxes, hidden, ctx_tab, hint, on_pick, on_find, Vec::new())
}

/// [`build`] with `after`: elements placed right after the last tab, before the search button
/// (Euro-Office puts a contextual tab there, such as the Header & Footer tab).
#[allow(clippy::too_many_arguments)]
pub fn build_with<V: 'static>(
    cx: &mut Context<V>,
    side: Side,
    current: usize,
    scale: f32,
    disabled: bool,
    look: Look,
    boxes: Boxes,
    hidden: impl Fn(usize) -> bool,
    ctx_tab: impl Fn(usize) -> bool,
    hint: impl Fn(usize) -> Option<String>,
    on_pick: impl Fn(&mut V, usize, &mut Context<V>) + Copy + 'static,
    on_find: impl Fn(&mut V, &mut Context<V>) + Copy + 'static,
    after: Vec<gpui::AnyElement>,
) -> Div {
    // **入りきらないときは折り返します**(2026-08-21)。
    //
    // 文章の画面は 100% で既に 1012 画素あり、120% にすると窓(1100)を
    // 超えて、表示タブに手が届かなくなりました。文字を大きくするのは
    // 「小さくて読めない」からなので、タブだけ小さいままにする道は取れません。
    // 押せない段が出るくらいなら、行が2段になる方がましです。
    let mut row =
        div().flex().flex_row().flex_wrap().items_end().min_h(px(scale * crate::theme::size::RIBBON_TABS_H))
            .px(px(crate::theme::size::TOOLBAR_PAD_X)).bg(look.row_bg);
    for (positions, tab) in tabs::merged().into_iter().enumerate() {
        let name = tab.name;
        let idx = match side {
            Side::Doc => tab.doc,
            Side::Sheet => tab.sheet,
        };
        let Some(i) = idx else {
            // この画面には無い段。**灰色で出す**(未実装のボタンと同じ描き方)
            row = row.child(
                div()
                    .id(SharedString::from(format!("tab{positions}")))
                    .px(px(scale * 12.0))
                    .h(px(scale * crate::theme::size::RIBBON_TABS_H))
                    .text_size(px(scale * 12.0))
                    .text_color(look.grey)
                    .flex()
                    .items_center()
                    .child(name),
            );
            continue;
        };
        if hidden(i) {
            // 文脈タブ(ピボットなど)は、出る条件が揃うまで出さない
            continue;
        }
        let on = i == current;
        let is_ctx = ctx_tab(i);
        // **段の場所を控える**(`@tab<編集画面の番号>`)。点検の道具が
        // 目分量でなく本当の座標を押せるようにする
        let rec = boxes.clone();
        let key: &'static str = Box::leak(format!("@tab{i}").into_boxed_str());
        let mark = gpui::canvas(
            move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                rec.borrow_mut().insert(
                    key,
                    (
                        f32::from(b.origin.x),
                        f32::from(b.origin.y),
                        f32::from(b.size.width),
                        f32::from(b.size.height),
                    ),
                );
            },
            |_, _: (), _, _| {},
        )
        .absolute()
        .size_full();
        let hover_fg = look.hover_fg;
        row = row.child(
            div()
                .id(SharedString::from(format!("tab{i}")))
                .relative()
                .child(mark)
                // Alt のキーヒントの札(出ているときだけ。黒地に白 — 名札と
                // 同じ。右肩に置き、上へはみ出させない)
                .children(hint(i).map(|h| {
                    div()
                        .absolute()
                        .top(px(0.0))
                        .right(px(-2.0))
                        .px_0p5()
                        .rounded_sm()
                        .bg(gpui::rgb(0x2B2F33))
                        .text_color(gpui::rgb(0xF2F5F7))
                        .text_size(px(scale * 9.5))
                        .child(SharedString::from(h))
                }))
                .px(px(scale * 12.0))
                .h(px(scale * crate::theme::size::RIBBON_TABS_H))
                // The selected tab is the ribbon card's colour, rounded at the top (5 px)
                .when(on && !is_ctx, |d| {
                    d.bg(look.tab_on_bg).rounded_t(px(crate::theme::size::RADIUS_TAB))
                })
                .when(is_ctx, |d| d.bg(look.ctx_bg).rounded_t(px(crate::theme::size::RADIUS_TAB)))
                .text_size(px(scale * 12.0))
                // 小窓中はタブも灰色・無反応(未実装のボタンと同じ描き方)
                .text_color(if disabled {
                    look.grey
                } else if is_ctx {
                    look.ctx_fg
                } else if on {
                    look.on_fg
                } else {
                    look.idle_fg
                })
                                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.text_color(hover_fg))
                        .on_click(cx.listener(move |v, _, _, cx| on_pick(v, i, cx)))
                })
                .flex()
                .items_center()
                .child(name),
        );
    }
    let find_hover = look.hover_fg;
    for el in after {
        row = row.child(el);
    }
    row.child(div().flex_1()).child(
        div()
            .id("tab-find")
            .px_2()
            .h(px(scale * crate::theme::size::RIBBON_TABS_H))
            .flex()
            .items_center()
            .text_size(px(scale * 12.0))
            .text_color(look.find_fg)
            .when(!disabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.text_color(find_hover))
                    .on_click(cx.listener(move |v, _, _, cx| on_find(v, cx)))
            })
            .child("🔍"),
    )
}

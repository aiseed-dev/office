//! **フォルダの中身の一覧 — 文章と表で1本**(統合の段7。2026-08-19 発注者
//! 「フォルダーの一覧は、ファイルを選択して開くためのものです」)。
//!
//! *どのタブでも同じ場所・同じ姿*で出します。前は writer と calc が同じ
//! 一覧を別々に描いていて、写しがずれる型でした(`ui::tabrow` と同じ形で
//! 1本にしています)。
//!
//! *描く位置は編集画面の右パネルのままです。* 一覧は設定・ページ・スタイルと
//! 同じ並びの1つの面で、aiseed-office 側に出すと**パネルが2枚**になります。
//! 動かしたのは「どう描くか」の持ち主です。
//!
//! **押したときに何をするかは、ここでは持ちません。** 呼ぶ側が
//! `cx.listener` で結びます — 埋め込みなら aiseed-office に頼み、単体なら
//! 自分で開く、という違いがアプリの側にあるためです。ここが持つのは
//! *行の見た目*と*押せるかどうか*までです。

use crate::folder;
use gpui::{div, prelude::*, px, Div, Rgba, SharedString, Stateful};

/// 色。**画面のテーマから受け取ります**(ここでは決めない)。
pub struct Look {
    /// 開ける物の名前
    pub fg: Rgba,
    /// 添えの字(フォルダ名・種類の札・開けない物)
    pub dim: Rgba,
    /// いま開いている行の地、と乗ったときの地
    pub hover: Rgba,
    /// 画面の拡大率(calc は `us` を掛ける。writer は 1.0)
    pub scale: f32,
}

/// The header of the list: the folder name, or a note that nothing is open.
///
/// Only the folder name is shown. Showing the whole path would wrap onto
/// several lines and take up room in the list.
pub fn header(look: &Look, dir: Option<&std::path::Path>) -> Div {
    let s = look.scale;
    match dir {
        None => div()
            .text_size(px(s * 11.0))
            .text_color(look.dim)
            .child(crate::t!("no_folder_open_file")),
        Some(d) => {
            let name = d
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| d.display().to_string());
            div().text_size(px(s * 10.5)).text_color(look.dim).child(SharedString::from(name))
        }
    }
}

/// **上のフォルダへ戻る行。** いちばん上のときは出しません。
///
/// 押す結び付けは呼ぶ側が足します(`row` と同じ作法)。
pub fn up_row(look: &Look, dir: &std::path::Path) -> Option<Stateful<Div>> {
    let parent = dir.parent()?.to_path_buf();
    let s = look.scale;
    Some(
        div()
            .id("fl-up")
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |st| st.bg(look.hover))
            .text_size(px(s * 11.5))
            .text_color(look.fg)
            .child(SharedString::from("‹"))
            .child(SharedString::from(crate::tf!(
                "up",
                parent.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| parent.display().to_string())
            ))),
    )
}

/// 「空のフォルダです」。
pub fn empty(look: &Look) -> Div {
    div()
        .text_size(px(look.scale * 11.0))
        .text_color(look.dim)
        .child(crate::t!("folder_empty"))
}

/// 並べる中身。**200 件で切ります** — 切ったことは呼ぶ側が言うこと。
/// 上限。これより多いフォルダでは、切ったことを画面に出します
pub const LIST_CAP: usize = 200;

/// 並べる物と、切って落とした数。
///
/// **黙って切りません**(2026-08-26)。前は 200 件で切っていて、
/// それ以上のファイルは*あるのに出ない*状態でした。
pub fn entries_with_rest(dir: &std::path::Path) -> (Vec<folder::Entry>, usize) {
    let all = folder::list(dir);
    let rest = all.len().saturating_sub(LIST_CAP);
    (all.into_iter().take(LIST_CAP).collect(), rest)
}

pub fn entries(dir: &std::path::Path) -> Vec<folder::Entry> {
    entries_with_rest(dir).0
}

/// 切って落とした分の断り。0 件なら出しません。
pub fn rest_note(look: &Look, rest: usize) -> Option<Div> {
    (rest > 0).then(|| {
        div()
            .text_size(px(look.scale * 10.5))
            .text_color(look.dim)
            .child(crate::tf!("more_not_shown_2", rest))
    })
}

/// 行の右に置く操作の絵(名前を変える・消す)。
///
/// **乗せたときだけ濃くなります。** いつも黒い字で「名前」「消す」が
/// 並んでいると、一覧そのものが読めません(2026-08-26 発注者
/// 「filemanager と同じユーザーインタフェースにしろ」)。
pub fn row_button(look: &Look, i: usize, mark: &'static str, _name: SharedString) -> Stateful<Div> {
    let s = look.scale;
    let hover = look.hover;
    let icon = match mark {
        "ren" => "icons/py-edit.svg",
        _ => "icons/cell-del.svg",
    };
    div()
        .id(SharedString::from(format!("fl-{mark}-{i}")))
        .flex_none()
        .p_0p5()
        .rounded_sm()
        .cursor_pointer()
        .opacity(0.45)
        .hover(move |st| st.bg(hover).opacity(1.0))
        .child(
            gpui::svg()
                .path(SharedString::from(icon))
                .size(px(s * 13.0))
                .text_color(look.fg),
        )
}

/// 一覧の頭に置く「新しく作る」の絵。
pub fn make_button(look: &Look, mark: &'static str, _name: SharedString) -> Stateful<Div> {
    let s = look.scale;
    let hover = look.hover;
    let icon = match mark {
        "folder" => "icons/py-folder.svg",
        "sheet" => "icons/instable.svg",
        _ => "icons/py-new.svg",
    };
    div()
        .id(SharedString::from(format!("fl-new-{mark}")))
        .flex_none()
        .p_1()
        .rounded_sm()
        .cursor_pointer()
        .hover(move |st| st.bg(hover))
        .child(
            gpui::svg()
                .path(SharedString::from(icon))
                .size(px(s * 15.0))
                .text_color(look.fg),
        )
}

/// The button "Get from Server" beside the buttons that make things: it has a text, because
/// a picture alone does not say what it does. The binding is the caller's, as for the others.
pub fn server_button(look: &Look) -> Stateful<Div> {
    let s = look.scale;
    let hover = look.hover;
    div()
        .id("fl-server-get")
        .flex_none()
        .px_1()
        .py_0p5()
        .rounded_sm()
        .cursor_pointer()
        .hover(move |st| st.bg(hover))
        .text_size(px(s * 11.0))
        .text_color(look.fg)
        .child(crate::t!("server_get"))
}

/// A right click on a row asks for the menu of the row (Upload to Server): `set` gets
/// [`crate::serverdlg::Ask::Menu`] with the place of the click in the window.
pub fn on_right<V: 'static>(
    line: Stateful<Div>,
    path: std::path::PathBuf,
    cx: &mut gpui::Context<V>,
    set: impl Fn(&mut V, crate::serverdlg::Ask) + 'static,
) -> Stateful<Div> {
    line.on_mouse_down(
        gpui::MouseButton::Right,
        cx.listener(move |v, ev: &gpui::MouseDownEvent, _, cx| {
            set(v, crate::serverdlg::Ask::Menu(path.clone(), ev.position));
            cx.notify();
        }),
    )
}

/// 行1つ。/// 行1つ。**押す結び付けは付いていません** — 呼ぶ側が
/// `.on_click(cx.listener(…))` を足します。
///
/// `開ける` が偽なら指の形も乗ったときの色も付けません —
/// **できないことを、できるように見せない**。
pub fn row(look: &Look, i: usize, e: &folder::Entry, current: bool) -> Stateful<Div> {
    let s = look.scale;
    // **フォルダも押せます**(2026-08-26)。`can_open()` は「この道具で
    // *中身を開ける*か」なので、フォルダは偽です。フォルダは開くのでは
    // なく*中へ入る*ので、押せるかどうかは別に見ます
    let pressable = e.kind.can_open() || e.kind == folder::Kind::Folder;
    let hover = look.hover;
    let mut line = div()
        .id(SharedString::from(format!("fl-{i}")))
        .px_1()
        .py_0p5()
        .rounded_sm()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .bg(if current { look.hover } else { gpui::transparent_black().into() })
        // **行の頭に絵。** 種類は絵で分かるので、右端に字で書きません
        // (ファイル管理の道具の作法。2026-08-26 発注者)
        .child(
            gpui::svg()
                .path(SharedString::from(icon_of(e.kind)))
                .size(px(s * 14.0))
                .flex_none()
                .text_color(if pressable { look.fg } else { look.dim }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(s * 11.5))
                .text_color(if pressable { look.fg } else { look.dim })
                .child(SharedString::from(e.name.clone())),
        );
    if pressable {
        line = line.cursor_pointer().hover(move |st| st.bg(hover));
    }
    line
}

/// 木の行1つ(IDE のプロジェクトパネルの形)。字下げと ▸/▾ つき。
///
/// `row` と同じ約束: 押す結び付けは呼ぶ側が `.on_click(cx.listener(…))` で
/// 足す。id も `fl-{i}` で `row` と同じなので、呼ぶ側の結び方は変わらない。
pub fn tree_row(look: &Look, i: usize, r: &crate::tree::Row, current: bool) -> Stateful<Div> {
    let s = look.scale;
    let e = &r.entry;
    let is_dir = e.kind == folder::Kind::Folder;
    let pressable = e.kind.can_open() || is_dir;
    let hover = look.hover;
    let twist = if !is_dir {
        ""
    } else if r.expanded {
        "▾"
    } else {
        "▸"
    };
    let mut line = div()
        .id(SharedString::from(format!("fl-{i}")))
        .pl(px(s * (4.0 + r.depth as f32 * 12.0)))
        .pr_1()
        .py_0p5()
        .rounded_sm()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .bg(if current { look.hover } else { gpui::transparent_black().into() })
        .child(
            div()
                .flex_none()
                .w(px(s * 10.0))
                .text_size(px(s * 9.0))
                .text_color(look.dim)
                .child(SharedString::from(twist)),
        )
        .child(
            gpui::svg()
                .path(SharedString::from(icon_of(e.kind)))
                .size(px(s * 14.0))
                .flex_none()
                .text_color(if pressable { look.fg } else { look.dim }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(s * 11.5))
                .text_color(if pressable { look.fg } else { look.dim })
                .child(SharedString::from(e.name.clone())),
        );
    if pressable {
        line = line.cursor_pointer().hover(move |st| st.bg(hover));
    }
    line
}

/// 種類に当てる絵。**フォルダと、それ以外**を見分けられれば足ります。
fn icon_of(k: folder::Kind) -> &'static str {
    match k {
        folder::Kind::Folder => "icons/py-folder.svg",
        folder::Kind::Sheet => "icons/instable.svg",
        folder::Kind::Doc => "icons/blankpage.svg",
        _ => "icons/blankpage.svg",
    }
}

//! calc — xlsx互換の表計算。writer とは**別のソフト**。
//!
//! Office を一つのソフトにしない。文書は writer、表は calc。
//! 共有するのは書式(docx/xlsx)だけ。
//!
//! **マクロは無い。** 表の中に実行コードを置かない設計で、
//! 「開く=実行」という攻撃経路を最初から持たない。
//!
//!   calc            空で開く
//!   calc 表.xlsx    その表を開く

pub(crate) use std::ops::Range;
pub(crate) use std::path::PathBuf;
pub(crate) use std::collections::HashMap;
pub(crate) use std::rc::Rc;

pub(crate) use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, SharedString, UTF16Selection, Window,
    WindowBounds, WindowOptions,
};
pub(crate) use gpui_platform::application;
pub(crate) use typeset::Editor;

pub(crate) use book::{Borders, CellFormat, HAlign};
pub(crate) use book::{Book, Cell, Pos, Value};
pub(crate) use book::calc::recalc;

/// The recalculation of the book of the app: afterwards the charts read from the file are drawn
/// again when the cells they read from changed
pub(crate) fn recalc_book(book: &mut book::Book, target: usize) {
    book::calc::recalc_book(book, target);
    sheet::xlsx::refresh_read_charts(book);
}

/// [`recalc_book`] for every sheet
pub(crate) fn recalc_all(book: &mut book::Book) {
    book::calc::recalc_all(book);
    sheet::xlsx::refresh_read_charts(book);
}

/// For a book just read from a file that holds values: the values stay
/// ([`book::calc::recalc_opened`])
pub(crate) fn recalc_opened(book: &mut book::Book) {
    book::calc::recalc_opened(book);
    sheet::xlsx::refresh_read_charts(book);
}

/// The command to calculate the whole workbook ([`book::calc::recalc_full`])
pub(crate) fn recalc_full(book: &mut book::Book) {
    book::calc::recalc_full(book);
    sheet::xlsx::refresh_read_charts(book);
}
pub(crate) use ui::{handler, ribbon, HasEditor};

// **関数の表は face へ移した**(2026-08-15)。名前も分類も説明も
// 絵を描かない物で、Kotlin / Swift のアプリも同じ表を読む。ここで
// 再公開しているので crate::funcs の呼び出しは今までどおり
// **calc が使うのは funcs だけ。** 14言語の表は face の中で
// funcs_tables が引くので、並べると使われない再公開になる
// (clippy が -D warnings で落とす)
pub(crate) use face::funcs;
// 14言語の突き合わせの試験だけが直に引く。**この試験は本当は face 側に
// 引っ越すべき**(表がそちらへ移ったので)— 別便で
#[cfg(test)]
pub(crate) use face::funcs_tables;
mod celledit;
mod util;
mod popups;
mod msgbox;
#[cfg(test)]
mod changed_tests;
pub(crate) use msgbox::MsgYes;
pub(crate) use util::*;
mod py;
#[cfg(test)]
pub(crate) use py::*;
mod io;
pub(crate) use io::*;
mod picked_data;
mod picked_look;
mod picks;
mod prompt_data;
mod press;
mod prompt_look;
mod symboldlg;
mod chartgal;
mod shapegal;
// RPC は**ユニックスソケットが設計**(この機械の中だけ・ネイティブファースト)。
// Windows ではソケットを開かない(`rpc::start` だけが `#[cfg(unix)]`)。
// **モジュールごと外してはいけない** — `impl ops::Host for Calc` がここに
// あり、ソケットの捌き手(ops::handle)がどの OS でも使う。
// 2026-09-06、app-v0.1.0-alpha.1 の Windows の組みで「Calc: ops::Host が
// 無い」と落ちて分かった(writer は前から同じ形)
/// 受け口(JSON 1行)。捌き手の本体は ops::handle
pub mod rpc;
pub use filepage::{xlsx_option_click, xlsx_option_rows};
mod cmd_cells;
mod cmd_data;
mod cmd_page;
mod cmd_pivot;
mod cmd_review;
mod cmds;
mod autosum;
mod dlg;
mod panels;
mod sidebar;
mod search;
mod large;
mod phonetic;
mod phoneticdlg;
mod largefilt;
mod filepage;
mod view;
mod view_dialogs;
mod view_grid;
mod view_lists;
mod view_marks;
mod view_ribbon;
mod view_status;
mod rib;
mod sortdlg;
mod cfdlg;
mod filt;
mod filtio;
mod form;
mod colordlg;
mod linkdlg;
mod movedlg;
mod seriesdlg;
mod groupdlg;
mod outline;
mod subtotal;
mod textcoldlg;
mod tblfmt;
mod pastedlg;
mod namedlg;
mod numdlg;
mod margdlg;
mod protdlg;
mod format_ui;
mod printdlg;
mod printpage;
mod numfmt;
mod input;
mod objects;
mod shapetext;
mod readshape;
mod shapedraw;
mod slant;
mod state;
/// The sheet as a part of another program's window (Flet's `OfficeworkSheet`)
mod part;
pub use part::{PartEvents, PartOptions};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod sweep_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod linefmt_tests;
#[cfg(test)]
mod tabledel_tests;
#[cfg(test)]
mod sheettab_tests;
#[cfg(test)]
mod findrep_tests;
#[cfg(test)]
mod lossy_tests;
#[cfg(test)]
mod mdpaste_tests;
#[cfg(test)]
mod skiphidden_tests;
#[cfg(test)]
mod objects_saved_tests;
#[cfg(test)]
mod sheetstate_tests;
#[cfg(test)]
mod cellstyle_tests;
#[cfg(test)]
mod adoc_picture_tests;
mod richedit;

/// 重複の削除の下ごしらえ((列, 見出し, 使うか) の並び, 見出しの行があるか)。
type DedupPrep = (Vec<(u32, String, bool)>, bool);
/// ボタンの箱の控え(id → x, y, 幅, 高さ)。点検の道具が読みます。
type ButtonBox = Rc<std::cell::RefCell<HashMap<&'static str, (f32, f32, f32, f32)>>>;
/// 掴んで動かしている物(番号, 掴んだ点, 掴んだときの左上)。
type GrabAt = (usize, (f32, f32), (f32, f32));
/// 上と同じで、**右下の角を掴んでいるか**(大きさを変える)が付いたもの。
type GrabAtAndCorner = (usize, (f32, f32), (f32, f32), bool);
/// 開いている一覧((鍵, 見出し) の並び, 出す場所)。
type OpenListOf = (Vec<(String, String)>, (f32, f32));

/// 一覧でしている仕事(2026-08-26)。**文章の画面と同じ**です。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FlJob {
    NewFolder,
    /// 新しい表(`.sheet.adoc`)
    NewSheet,
    Rename(PathBuf),
    Delete(PathBuf),
}

/// **取り消しの控え1つ。**
///
/// セルだけを触る操作は、**触ったセルの前の中身**だけを控えます
/// (2026-08-31 発注者「編集のたびにシートを丸ごと写すのはやめられる
/// でしょう」)。20 万セルの表で、1回の編集ごとに 36ms 掛かっていました。
///
/// 列幅や結合のように**構造を変える操作**は、いままでどおり丸ごと控えます。
/// 何が変わるか分からない操作を差分で追うと、戻し損ねる方が重いためです。
#[derive(Clone)]
pub(crate) enum UndoStep {
    /// シートを丸ごと(構造を変える操作)。**箱に入れます** —
    /// 差分の側との大きさの差が大きく、控えの列が丸ごとの大きさで揃うため
    WholeBook(usize, Box<book::Sheet>),
    /// セルだけの差分。`None` は「そこにセルが無かった」。
    /// The third is the heights of the rows and their automatic heights (typing can make a row
    /// taller), the fourth the readings of the same cells
    Changes(usize, Vec<(Pos, Option<book::Cell>)>, Vec<(u32, Option<f32>, Option<f32>)>, Vec<(Pos, Option<book::PhData>)>),
    /// The widths of columns that a number made wider, and their automatic widths, beside the
    /// cells of the same step
    ColWidth(usize, Vec<(u32, Option<f32>, Option<f32>)>),
    /// The name of the format of the workbook (`book.format`), kept with the sheets of the
    /// step that changes the format. The number is the sheet that shows when it is taken back.
    Format(usize, Option<String>),
    /// Whether the workbook recommends being opened read-only (`book.read_only_rec`)
    ReadOnlyRec(usize, bool),
    /// The colours of the workbook's theme (`book.theme`)
    Theme(usize, Vec<String>),
    /// The protection of the workbook structure (`book.lock_structure` and its password)
    LockStructure(usize, bool, Option<book::ProtectKey>),
    /// The pivot tables of the workbook (`book.pivots`): their settings, and whether they
    /// exist, belong to the step that changes them
    Pivots(usize, Box<(Vec<book::PivotDef>, Vec<book::pivot::CarriedPivot>)>),
    /// The defined names kept as the file wrote them (`book.names_raw`), which follow the rows
    NamesRaw(usize, Vec<String>),
    /// The list of sheets itself (insert, delete, copy, move, hide): the sheets in their order,
    /// the raw defined names, the pivot tables and the place each sheet was left at. The number
    /// is the sheet that shows when it is taken back.
    Layout(usize, Box<Layout>),
}

/// What `UndoStep::Layout` keeps
#[derive(Clone)]
pub(crate) struct Layout {
    pub(crate) sheets: Vec<book::Sheet>,
    pub(crate) names_raw: Vec<String>,
    pub(crate) pivots: Vec<book::PivotDef>,
    pub(crate) carried_pivots: Vec<book::pivot::CarriedPivot>,
    pub(crate) ui: Vec<(Pos, Pos, Option<Pos>)>,
}

impl UndoStep {
    /// どのシートの控えか
    pub(crate) fn sheet(&self) -> usize {
        match self {
            UndoStep::WholeBook(i, _) | UndoStep::Changes(i, _, _, _) | UndoStep::ColWidth(i, _) | UndoStep::Format(i, _) | UndoStep::ReadOnlyRec(i, _) | UndoStep::Theme(i, _) | UndoStep::LockStructure(i, _, _) | UndoStep::Pivots(i, _) | UndoStep::NamesRaw(i, _) | UndoStep::Layout(i, _) => *i,
        }
    }
}


pub struct Calc {
    /// Identity of this book tab for the sockets of its macros (see `ops::next_tab_id`)
    tab_id: u64,
    focus: FocusHandle,
    book: Book,
    active: usize,
    cursor: Pos,
    /// The far corner of a range selection; the cursor is the active cell, the first one
    /// selected (Euro-Office). None: one cell. A selection of whole columns or rows is
    /// kept as (last row or column, 0) .. (0, ...) and its active cell is `whole_line_origin`.
    anchor: Option<Pos>,
    /// The rectangle of a selection whose active cell moved inside it (Enter, Tab): (first,
    /// last, the `anchor` it belongs to). Valid only while the anchor is the same and the
    /// cursor is inside it, so any other change of the selection ends it.
    sel_box: Option<(Pos, Pos, Option<Pos>)>,
    /// The runs of the text being edited in the cell at (sheet, position): the parts of it that
    /// differ from the cell's format. None: the cell has none (or they are not known yet).
    edit_rich: Option<(usize, Pos, richedit::RichEdit)>,
    /// ドラッグ選択の始点(マウスの左を押した位置。離すと終わる)
    drag: Option<Pos>,
    /// 見出しの境界を掴んだドラッグ(列幅・行高)。セル選択の drag とは別
    size_drag: Option<SizeDrag>,
    /// 見出しを掴んだ選択ドラッグ(列か, 始まりの番号)。B→D と撫でて複数列
    head_drag: Option<(bool, u32)>,
    /// 画像の復号の控え(実体のアドレス → GPUI の画像)。
    /// 毎フレーム作り直すと復号と転送をやり直すことになる
    img_cache: std::cell::RefCell<std::collections::HashMap<usize, std::sync::Arc<gpui::Image>>>,
    /// The pictures that are cut or turned, made for the size they are shown at, with their box
    #[allow(clippy::type_complexity)]
    cut_pictures: std::cell::RefCell<std::collections::HashMap<usize, Option<(std::sync::Arc<gpui::Image>, [f32; 4])>>>,
    /// 検索と置換の検索語(パネルを2枚続けて使う間の控え。次回の初期値にもなる)
    find_term: Option<String>,
    /// ゴールシークの途中の控え(目標セル, 目標値)
    goal: Option<(Pos, f64)>,
    /// ピボットの聞き取りの途中経過(元の範囲・見出し・決めた欄)
    pivot_pend: Option<PivotPend>,
    /// いま並べているおすすめのピボットの候補。押された番号で引きます
    pivot_suggests: Vec<crate::util::PivotSuggest>,
    /// 並べ替えの「拡張しますか」の聞き取り中(昇順か)。Esc でやめる
    sort_pend: Option<bool>,
    /// 一覧(pick)の題 — いま何を選んでいるか(ピボットの段など)。
    /// 一覧の上に太字で出す。閉じるときに消す
    pick_note: Option<SharedString>,
    /// ピボットの絞り込みの聞き取り中: (指図の番号, 見出し, 隠す値の作業用)
    pivot_flt: Option<(usize, String, std::collections::BTreeSet<String>)>,
    /// Several pivot tables are being laid out as one step of Undo (Refresh All)
    pivot_one_step: bool,
    /// 重複の削除の下ごしらえ: (列番号, 見せる名前, 比べるか) の列と「先頭行は見出し」
    pub(crate) dedup_pend: Option<DedupPrep>,
    /// 条件付き書式のルールの管理で選んだ規則(sheet.cond の添字)
    pub(crate) cond_pend: Option<usize>,
    /// テキスト取り込みの下ごしらえ(ウィザードのパネルが持つ)
    pub(crate) import_pend: Option<crate::py::ImportPend>,
    /// 既定の書体(実在する家族に解決済み)。「Noto Sans JP」の名指しは
    /// 入っていない機械で**素通りして太字も効かなくなる**(発注者報告)
    pub(crate) font_name: gpui::SharedString,
    /// Font families the screen met while drawing (cells and text boxes) and
    /// has not registered with GPUI yet. Word's and Excel's bundled fonts are
    /// not system fonts, so without registering them the screen falls back
    /// to its default font while the PDF uses the right one (2026-09-24)
    pub(crate) fonts_want: std::cell::RefCell<Vec<String>>,
    /// The families and faces (file#index) already registered
    pub(crate) fonts_added: std::cell::RefCell<std::collections::HashSet<String>>,
    /// What the fonts were last gathered for (sheet, edits, cells, shapes,
    /// book path); they are gathered again when this changes
    pub(crate) fonts_key: Option<(usize, u64, usize, usize, String)>,
    /// 罫線のアイコンの格子パレット(開いている位置)。掛けても閉じない
    pub(crate) border_pal: Option<(f32, f32)>,
    /// The submenu open in the Borders menu: `bp-style` or `bp-color`
    pub(crate) border_sub: Option<&'static str>,
    /// The Borders menu shows only the line style samples: it was opened from the Cell settings
    /// panel on the right (a pick closes it)
    pub(crate) border_style_only: bool,
    /// **操作の記録**(発注者 2026-08-15)。始めると、手でやった操作が
    /// Python の行として溜まる。止めると .py になり、編集の道具で開く。
    /// 主従が逆転した今、これが「何を書けばいいか」を教える唯一の道具。
    /// **書くのは記録だけ** — ブックを開く行は足さない(2026-08-16)。
    /// 走らせる物にするのは人の手で、置き場も別(records)
    pub(crate) rec: Option<Vec<String>>,
    /// **書式の差分を全部は言い表せなかった**(罫線・字下げ・回転など、
    /// Python の口がまだ無い項目が動いた)。立っていれば、行が書けていても
    /// 穴の註を残す — 半分だけ走るマクロは、走らないマクロより悪い
    pub(crate) rec_fmt_partial: bool,
    /// 記録に**最後に書いた選択の範囲**。次の行を書くときにここと違って
    /// いたら、先に `select()` の行を入れる(矢印1回ごとに書くと洪水になる)
    pub(crate) rec_sel: Option<String>,
    /// The names of the sheets the recorded lines refer to (`s`, `s_Data`, ...),
    /// in the order they came; `rec_stop` binds each to its sheet at the top of
    /// `main()`
    pub(crate) rec_sheets: Vec<String>,
    /// Recording is paused (View > Pause recording): nothing is written until it is resumed
    pub(crate) rec_paused: bool,
    /// フィルハンドル(選択枠の右下の角)のドラッグ中。
    /// (元の選択の左上, 右下, いまの伸ばし先, Ctrl)。離した時に写す。
    /// Ctrl は本家と同じ「既定の裏返し」— 写す↔連続データ
    pub(crate) fill_drag: Option<(Pos, Pos, Pos, bool)>,
    /// 格子の面の窓の中での位置と大きさ(x, y, 幅, 高さ px)。描くたびに書く。
    /// リボンを押した窓の座標を、格子の面の座標に直すのに要る
    pub(crate) pane_box: std::cell::Cell<(f32, f32, f32, f32)>,
    /// Where the IME candidate window was last placed (the selected cell's
    /// left edge in the window; None while the view has no keyboard focus). It
    /// is set again only when the cell moves, the view gets the keyboard, or
    /// the user clicks: asking the input method on every frame ends a composition.
    pub(crate) ime_told: std::cell::Cell<Option<Bounds<gpui::Pixels>>>,
    /// **いま開こうとしている一覧を出す場所。** リボンのボタンを押した
    /// ときだけ入り、run_cmd を抜けたら消える。None ならセルの下に出す
    pub(crate) pop_at: Option<(f32, f32)>,
    /// The id the ribbon button that opened the list now showing was pressed with, so that
    /// the button turns its drop-down caret up while the list is open (Euro-Office)
    pub(crate) open_btn: Option<&'static str>,
    /// The first sheet tab drawn in the tab bar; the arrows beside the tabs move it
    /// (Euro-Office's "scroll sheet list left/right").
    pub(crate) tab_first: usize,
    /// The ribbon's "more" panel is open.
    pub(crate) more_open: bool,
    /// The text of Euro-Office's warning window, when one is open (see `msgbox.rs`)
    pub(crate) msg_box: Option<String>,
    /// What Yes does when the warning window asks a question (None: it only has OK)
    pub(crate) msg_yes: Option<msgbox::MsgYes>,
    /// The window is Euro-Office's information window (a blue mark, the title Information)
    pub(crate) msg_info: bool,
    /// What Text to Columns cuts at (the characters and the text qualifier), kept while the
    /// question about the cells to the right is open
    pub(crate) split_pending: Option<(Vec<char>, Option<char>)>,
    /// The drop-downs open at the last press / last frame (see `popups.rs`)
    pop_press: Option<(popups::PopState, bool)>,
    pop_prev: popups::PopState,
    /// The cell styles gallery's drop panel is open.
    pub(crate) gallery_open: bool,
    /// The Sort window (levels), when open.
    pub(crate) sort_dlg: Option<sortdlg::SortDlg>,
    /// The open dialog of the Euro-Office kind (see form.rs), when one is open.
    pub(crate) form: Option<form::Form>,
    /// Protected ranges with a password that were unlocked in this session, as (sheet name, range
    /// name). Euro-Office asks once per range and lets the user edit until the file is closed.
    pub(crate) ranges_open: std::collections::BTreeSet<(String, String)>,
    /// The submenu open beside the filter window's menu: 0 none, 1 number/text filters, 2 filter by
    /// cell colour, 3 by font colour, 4 sort by cell colour, 5 sort by font colour.
    pub(crate) filter_sub: u8,
    /// State of the grid's scroll bars (ui::scrollbar).
    pub(crate) vbar: Rc<ui::scrollbar::BarState>,
    /// The thin scroll bars of the value list of the filter window and of the Insert function list
    pub(crate) thin_filter: Rc<ui::thinbar::ThinBar>,
    pub(crate) thin_fn: Rc<ui::thinbar::ThinBar>,
    /// The function list while typing a formula
    pub(crate) thin_ac: Rc<ui::thinbar::ThinBar>,
    pub(crate) hbar: Rc<ui::scrollbar::BarState>,
    /// The list of zooms of the status bar is open.
    pub(crate) zoom_open: bool,
    /// The columns' hidden values when the filter list was opened, so that Cancel and Esc can
    /// put them back (the list takes effect at once, as a preview, and OK keeps it).
    pub(crate) filter_backup: Option<std::collections::BTreeMap<u32, std::collections::BTreeSet<String>>>,
    /// The formula bar is grown to several lines (the arrow at its right end).
    pub(crate) fbar_expand: bool,
    /// Which items of the status bar are shown, as in Euro-Office's status bar menu:
    /// saving status, average, count, minimum, maximum, sum.
    pub(crate) sb_show: [bool; 6],
    /// この品書きは**子から直に開いた**(リボンの「条件付き書式」など)。
    /// 親を通っていないので、Esc は子と親をまとめて閉じる — でないと
    /// 押した覚えのない親の品書きが出てくる(2026-08-08 一巡点検で発見)
    pub(crate) menu_direct: bool,
    /// 中身を変えた回数(控えを取るたびに1つ増える)。**画面の一巡点検が
    /// 「押して何か起きたか」を見るのに使う**(tools/ribbon_sweep.py)
    pub(crate) edits: u64,
    /// The sheets that were already said to be long (more than `WARN_ROWS` rows) and are
    /// not said again until the book is opened again; by sheet name
    pub(crate) long_warned: std::collections::HashSet<String>,
    /// An edit was made since the sheets were last counted for the long-sheet notice
    pub(crate) long_check: bool,
    /// A format command that a large table refused: the reason stays in the status bar even
    /// when the command's own code goes on to write its "done" message (the refusal is shown
    /// at the next redraw)
    pub(crate) fmt_refusal: Option<SharedString>,
    /// リボンのボタンの場所(命令の名前 → 窓の中の x, y, 幅, 高さ)。
    /// 描くたびに書く。一覧を**押したボタンの真下**に出すのに要る
    pub(crate) btn_box: ButtonBox,
    /// いま開いている一覧を開いたリボンのボタンの幅。**幅の決め方が変わる** —
    /// セルから開いた一覧(0.0)は列の幅に合わせるが、リボンからのものは
    /// 中身に合わせ、ボタンの幅を下限・POP_W を上限にする
    pub(crate) pop_btn_w: std::cell::Cell<f32>,
    /// **開く元の上辺**(格子の面を基準にした y)。一覧が下に入らないとき
    /// 上へ開くのに要る(発注者 2026-08-15「場所によっては上に出さないと
    /// いけなかったり、上下に出す場合もある」)。pop_anchor が入れる
    pub(crate) pop_top: std::cell::Cell<f32>,
    /// 罫線のペン(線種と色)。罫線の一覧から掛けるときに使う
    pen_style: book::BStyle,
    pen_color: Option<u32>,
    /// The theme colour of the pen, when it was chosen from the theme (number, tint x 1000)
    pen_theme: Option<(u8, i32)>,
    /// ヘッダー/フッターの聞き取り中: (フッターか, 0=左 1=中 2=右)
    hf_pend: Option<(bool, u8)>,
    /// 名前を定義する途中(名前, 参照)。**適用範囲を訊く2段目まで持つ** —
    /// 範囲まで選んで初めて名前が入る(途中でやめたら何も残らない)
    name_new: Option<(String, String)>,
    /// 結合の確認待ちの種類(中央/横方向/結合だけ)
    /// 書式のコピー(刷毛)で持っている書式。次のクリックで塗って手放す
    /// The formats of the cells that Copy Style picked up (the rows of the source range)
    brush: Option<Vec<Vec<CellFormat>>>,
    /// While the mouse is down after a click with the brush: the formats and the range that
    /// the click painted. The drag paints the range it ends on, as one step with the click
    brush_paint: Option<(Vec<Vec<CellFormat>>, (Pos, Pos))>,
    /// 右クリックメニューの出どころ(Some(true)=列見出し / Some(false)=行見出し)
    menu_head: Option<bool>,
    /// The menu at `menu_at` is the one a ribbon button opens (the Format button), not the
    /// cell's context menu. Holds the button's id.
    pub(crate) menu_rib: Option<&'static str>,
    /// Where that menu opens, in the window's coordinates.
    pub(crate) menu_rib_at: (f32, f32),
    /// Where the view's own top-left corner is in the window (the shell draws its tab bar
    /// above); set while drawing.
    pub(crate) root_origin: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    /// The width of the view's root as last drawn. A part with a ribbon fits the ribbon's
    /// buttons into it (the control's width), not into the grid's pane.
    pub(crate) root_w: std::rc::Rc<std::cell::Cell<f32>>,
    /// スライサー(列の値を押して絞る板)。**見え方だけ** —
    /// 絞り込みと同じで、保存される中身は変わらない。
    ///
    /// **何枚でも開ける**(2026-08-13。前は `Option<Slicer>` の1枚だった)。
    /// 全部の板が同時に効く=**かつ**で絞る(Excel と同じ)
    slicers: Vec<Slicer>,
    /// いま触っている板(`slicers` の番号)。Alt+S / Alt+C と Esc が
    /// どの板に効くかを決める。板を押すたびに移る
    slicer_sel: usize,
    /// 設定の板を開いているか(大きさ・列数・スタイル・位置)。
    /// **いま触っている板のもの**を出す
    slicer_cfg: bool,
    /// 板の移動(番号, つかんだ点, つかんだときの左上)
    slicer_drag: Option<GrabAt>,
    /// コメントを見せるか(共同編集タブで切替。隠しても付いたまま)
    show_comments: bool,
    /// The cell the pointer rests on, when it has a comment: its card is shown
    cm_hover: Option<Pos>,
    /// The cell whose comment was opened from the menu: its card stays while the cursor stays
    cm_pin: Option<Pos>,
    /// The place of the comment card on the last paint (x, y, width, height), so that the
    /// card stays while the pointer moves onto it
    cm_card_rect: std::cell::Cell<Option<(f32, f32, f32, f32)>>,
    /// 数学オートコレクト(`\alpha ` → `α `)を掛けるか。器は settings.toml。
    /// **既定は入** — 打っても何も起きないより、Backspace で戻せる形で
    /// 働くほうが分かる(戻せることが要件。台帳の札)
    autocorrect: bool,
    /// コメントの一覧の板(開いていれば並べ方を持つ)。**ブック全体**を並べる
    comment_list: Option<CommentList>,
    /// **Alt のキーヒント。** `Some(打った途中の札)` で出ている。
    /// 空なら段の札、段を選んだあとはその段のボタンの札
    key_hint: Option<String>,
    /// Alt を押してから、まだ他の鍵を使っていない。
    /// **Alt を単独で離した時だけ**ヒントを出すための見張り —
    /// Alt+S のような組み合わせのあとに出ては邪魔になる
    alt_armed: bool,
    /// 暗号化のパスワード(次の保存から効く。開いた暗号化ブックからも入る)
    encrypt_pw: Option<String>,
    /// 「開くために聞いている」パスワード待ちのファイル
    pw_pending: Option<PathBuf>,
    /// A copy of a recovery that waits for its password (path, shown name)
    pw_recover: Option<(PathBuf, String)>,
    /// The recovery copy this workbook was opened from. It is removed when the workbook is saved
    pub(crate) recovered_from: Option<PathBuf>,
    /// pick の一覧が指す実体(バージョン履歴・プラグインの表示名 → パス)
    pick_paths: Vec<(String, PathBuf)>,
    /// PY のスピルの台帳(シート番号, アンカー → 行×列)。次の計算で前の面を消す
    py_spills: std::collections::HashMap<(usize, Pos), (u32, u32)>,
    /// UDF を計算し終えたときの**セルごとの**指紋
    /// (シート番号, セル) → 引数の指紋。これと今の指紋が食い違うセルだけを
    /// 計算し直す。**シート全体で1つの指紋だと駄目**だった(2026-08-14):
    /// 走っている最中に増えたセルまで「計算済み」と控えてしまい、二度と
    /// 走らない(表の3行目だけ #PY? が残る)。差分にすると重さも消える —
    /// 変わっていないセルは python に投げない(発注者「UDF の呼び出しは重い」)
    udf_stamp: std::collections::HashMap<(usize, Pos), u64>,
    /// UDF の計算が走っている最中(二重に走らせない)
    udf_busy: bool,
    /// The macros dialog (View > Macros), shared with writer (`ui::macrodlg`)
    macro_dlg: Option<ui::macrodlg::MacroDialog>,
    /// plugins の手続きが走っている最中。この間 rpc の書き込みは undo の節目を
    /// 作らない — 手続きが何回セルを書いても **Ctrl+Z 一回で戻る**
    rpc_batch: bool,
    /// トレースの光り(参照元=青緑 / 参照先=橙)。見え方だけ、保存されない
    trace: Vec<(Pos, bool)>,
    /// What the trace shows: true for precedents, false for dependents (the Remove Arrows
    /// list removes either kind)
    trace_prec: bool,
    /// 自分が置いた排他ロック(閉じるとき・別のファイルを開くときに外す)
    my_lock: Option<PathBuf>,
    /// The template an untitled workbook was made from (`.xltx`): its parts (theme, styles,
    /// pictures) are carried over into the first save, which asks for a name
    template_src: Option<PathBuf>,
    /// 先客の名乗り(このファイルは誰かが開いている)。上書き保存を止める
    locked_by: Option<String>,
    /// 選択中の図形(shapes_new の番号)。Esc/他クリックで解除、Del で削除
    shape_sel: Option<usize>,
    /// The selected shape read from the file (`Sheet::shapes`), which moves, resizes, goes and takes text
    rsel: Option<usize>,
    /// Its drag, as `shape_drag`
    rdrag: Option<GrabAtAndCorner>,
    /// A shape, a picture, a point or the turning handle was pressed: the step for Undo is made
    /// when the pointer moves, so that a click that only selects makes none
    grabbed: bool,
    /// The runs and paragraph looks of the shape text being edited
    shape_edit: Option<shapetext::ShapeEdit>,
    /// 図形のドラッグ(番号, 掴んだ格子px, 掴んだ時のアンカーの格子px, 大きさ変更か)
    shape_drag: Option<GrabAtAndCorner>,
    /// 図形の回転ドラッグ(枠の上の丸を掴んでいる間だけ Some)
    shape_rot: Option<usize>,
    /// **ポイントの編集**(頂点をつまむモード)。図形の番号。
    /// このモードの間は、枠のドラッグではなく点のドラッグになる
    point_edit: Option<usize>,
    /// いまつまんでいる取っ手(点の番号, 種類)
    pt_drag: Option<(usize, PtHandle)>,
    /// Ctrl+クリックで足した図形(shape_sel が主、こちらは控え。整列が使う)
    shape_multi: Vec<usize>,
    /// いま出ているメニューは図形の専用メニューか(右クリックが図形の上)
    menu_shape: bool,
    /// 図形の切り取り/コピーの控え(セルのクリップボードとは別の器)
    shape_clip: Option<book::SheetShape>,
    /// The last copy or cut was a shape's, so Ctrl+V brings the shape (a copy of cells clears it)
    shape_clip_live: bool,
    /// データテーブルのパネルの途中(列の入力セル)。行のパネルの確定まで持つ
    dt_col: Option<Pos>,
    /// 変更履歴の記録中: 開始時点の「打った姿」の写し(シート名 → セル)。
    /// **writer と同じ型** — 操作を拾わず、止めたときに差分を数える
    #[allow(clippy::type_complexity)]
    track_from: Option<Vec<(String, std::collections::BTreeMap<Pos, String>)>>,
    /// 選んでいる画像(images_new の番号)。グラフもここ
    img_sel: Option<usize>,
    img_drag: Option<GrabAtAndCorner>,
    /// ホイールの端数(触パネルの細かい送りを捨てずに貯める)
    wheel: (f32, f32),
    /// 窓の大きさ(px)。描画のたびに実測 — **見える範囲**の計算に使う。
    /// セルの大きさは設定どおり固定で、窓に合わせて伸縮させない
    view_w_px: f32,
    view_h_px: f32,
    /// このセルで**編集を始めた**(F2・ダブルクリック・打ち始め)。
    /// 立っていない間の最初の打鍵は、既存の中身を消して置き換える
    /// (Excel の作法)。セルを移ると降りる(sync_input)
    edit_armed: bool,
    /// The cell was typed over (Euro-Office's editor without focus): the arrow keys end the
    /// entry and move to the next cell. F2, a double click, a click in the editor or in the
    /// formula bar give the editor the focus: the arrow keys then move the caret
    edit_enter: bool,
    /// What the IME typed into the cell being edited, for the reading (furigana) of the cell
    typed: lang::ja::typed::Typed,
    /// The reference put in by the arrow keys while a formula is typed: the cell the pick
    /// started at, the cell it stands at now and the text range of the reference. It is valid
    /// only while the caret sits at the end of that range and the text there is the reference
    ref_kb: Option<(Pos, Pos, std::ops::Range<usize>)>,
    /// A mouse press in the editor is selecting text: 1 the cell editor box, 2 the formula bar
    edit_drag: u8,
    /// The caret is in the shown half of its blink
    caret_on: bool,
    /// What the editor looked like at the last blink (text, caret, selection): a change keeps
    /// the caret shown for a moment, so that it does not blink while typing
    caret_sig: (String, usize, std::ops::Range<usize>),
    /// Pictures of rotated cell text, by cell text and format
    rot_cache: std::cell::RefCell<HashMap<String, std::sync::Arc<gpui::Image>>>,
    /// The caret is in the formula bar (the candidate window of the input method goes there)
    bar_edit: bool,
    /// Where the cell editor box and its lines stood in the last frame
    edit_hit: std::cell::RefCell<Option<celledit::EditHit>>,
    /// Where the text of the shape being edited stood in the last frame
    shape_hit: std::cell::RefCell<Option<shapedraw::ShapeHit>>,
    /// The formula bar's text box in the last frame
    bar_hit: std::cell::RefCell<Option<celledit::BarHit>>,
    /// The formula bar's text area (window coordinates: x, y, width, height)
    bar_box: Rc<std::cell::Cell<(f32, f32, f32, f32)>>,
    /// 名前ボックスの打ちかけ(数式バーの左端)。番地・範囲・名前で飛び、
    /// 知らない名前なら**いまの選択に付ける**(Excel の名前ボックスと同じ)
    name_edit: Option<Editor>,
    /// The text in `name_edit` is the Zoom box of the View tab, not the name box
    zoom_typing: bool,
    /// Keys of the rows of the open list that show a check mark (the current value)
    pick_checked: Vec<String>,
    /// 「関数を挿入」の小窓(検索・分類・一覧・説明)
    fn_dlg: Option<FnDlg>,
    /// 「関数の引数」の画面(次へ、で進む第2段)
    fn_args: Option<FnArgs>,
    /// 式の直入力中のセル掴み(起点, 入れた参照の文字の範囲)。
    /// クリックで参照がカーソルに入り、ドラッグで範囲(A1:C9)に伸びる
    ref_pick: Option<(Pos, std::ops::Range<usize>)>,
    /// 終了確認のパネル(未保存の変更があるときに出る。窓の中の中央)
    quit_ask: bool,
    /// The folder whose "macros are stopped" notice was closed in this window,
    /// with the count of refused macros at that time (`pyrun::refusals`); a
    /// different folder or a new refusal shows the notice again
    folder_notice_closed: Option<(std::path::PathBuf, u64)>,
    /// 右クリックのメニュー(出ている場所。格子領域の px)
    menu_at: Option<(f32, f32)>,
    /// 開いている子メニュー(挿入▸ など)
    menu_sub: Option<&'static str>,
    /// 「ドロップダウンリストから選択」などの一覧(候補, 出す場所)。
    ///
    /// 候補は**(鍵, 見出し)の組**。鍵は日本語のまま — `apply_pick` の照合も
    /// 色見本の引き当ても鍵で行う。見出しだけが画面の言語に訳される。
    /// 中身が値そのもの(書体名・ファイル名・シート名など)のときは
    /// [`plain`] で鍵と見出しを同じにする。
    pick: Option<OpenListOf>,
    /// pick の中身の意味: "value"=セルに入れる / "font"=書体 / "size"=文字の大きさ
    pick_kind: &'static str,
    /// 絞り込みつきの一覧のときの検索欄。**Some の間はここへ打鍵が流れる**。
    /// 打つほど一覧が絞られる(書体・入力規則)。素の一覧では None
    pick_filter: Option<Editor>,
    /// 一覧の中で今どれを選んでいるか(↑↓で動く。**絞り込み後の並びの添字**)。
    /// 開くとき今の値の位置へ送る。Enter でここを確定する
    pick_sel: usize,
    /// The arrow keys have moved the selection of the open list: until then no row is
    /// highlighted (the mouse highlights the row under the pointer)
    pick_kbd: bool,
    /// シートのタブのメニューが指しているシート(右クリックで開く)。
    /// 改名・色の2段目のパネルが閉じるまで持ち越す
    sheet_menu_at: Option<usize>,
    /// 書式の小窓(セルをフォーマットする)。範囲を選び直しながら使える
    fmt_panel: Option<(f32, f32)>,
    /// 小さな入力のパネル(種類, 入力欄)。"name"=名前の定義。開いている間は打鍵がここへ
    prompt: Option<(&'static str, Editor)>,
    /// カスタムプロパティを足す途中(名前, 型)。名前 → 型 → 値 の3段を
    /// 小窓の連なりで訊く(小計・ゴールシークと同じ運び)。**値まで打って
    /// 初めて足す** — 途中でやめたら何も残らない
    prop_add: Option<(String, PropKind)>,
    /// パスワードを伏せずに出すか。**小窓を開くたびに false へ戻す** —
    /// 前に見せたまま次の人が開く、を起こさない(2026-08-13、台帳
    /// 「パスワード表示/非表示アイコン」)
    pw_show: bool,
    /// 暗号化のパスワードの**1回目**。2回目と突き合わせてから掛けます。
    /// 打ち間違えたパスワードで包むと、**そのファイルは誰にも開けません** —
    /// 元に戻す手がないので、ここだけは2回聞きます
    pw_first: Option<String>,
    /// The files read with faulty parts in this view (a damaged workbook, or one pieced
    /// together from a broken zip). Save asks for a name for such a workbook, and none of
    /// these files is written over ([`Self::save_to`])
    damaged: Vec<ops::Damaged>,
    /// The file of this view as it was last read or written here: a save asks before it writes
    /// over what another program put there since, and carries over the parts of this one
    seen: Option<ops::Seen>,
    /// The file being read; it goes to `seen` when the workbook is on the screen
    reading: Option<ops::Seen>,
    /// The .xls file this workbook was read from. An .xls is never written, so the workbook
    /// has no path; Save and Save As propose the same name with `.xlsx` in the same folder.
    /// Cleared by `set_path`
    save_hint: Option<std::path::PathBuf>,
    /// Made by the Excel workbook tile of the home page: the first Save proposes `.xlsx`
    want_xlsx: bool,
    /// The file an untitled workbook was opened from (an .xls or a template). The title and
    /// the tab show its name while `path` is empty; it is never a place to save to.
    shown_src: Option<std::path::PathBuf>,
    /// 次に描くグラフの置き場(ピボットグラフが指す)。1回で消えます
    chart_dest: Option<Pos>,
    /// 拾い直しを聞いている間の控え(ファイルの道, 中身)
    repair_pend: Option<(std::path::PathBuf, Vec<u8>)>,
    /// 数式を値の代わりに出す(数式の表示)
    show_formulas: bool,
    /// 画面の窓の左上(スクロール)。**表は画面より大きい**
    view: Pos,
    /// 固定する行数・列数(見出しを置き去りにしないため)。カーソル位置で決める
    frozen: Option<Pos>,
    /// 固定した枠に影を付ける(本家の viewtab:freezeshadow。見た目だけ)
    freeze_shadow: bool,
    /// ウィンドウの分割(上の帯の行数・左の帯の列数)。固定と似ていますが、
    /// **帯の側もスクロールできる**のが違いです。離れた2か所を見比べるための
    /// もので、固定とは同時に使えません(片方を入れると相手を外します)。
    /// 画面だけの状態で、ファイルには残しません
    split: Option<Pos>,
    /// 分割した帯の先頭(帯そのもののスクロール位置)。固定の帯は必ず
    /// 先頭からですが、分割の帯は動きます
    split_view: Pos,
    /// オートフィルタ(Excel の▼)。**見え方だけ** — 保存される中身は
    /// 変わらず、閉じれば消える。範囲の1行目が見出しで、列ごとに
    /// 「隠す値」を持つ(map に無い列は素通し)
    auto_filter: Option<AutoFilter>,
    /// The other filters of the sheet shown (the sheet's AutoFilter and the filters of the tables
    /// are all on at once, as in Euro-Office). `auto_filter` is the one that is worked on: the
    /// one whose button was pressed last or that holds the cursor; `focus_filter_at` and
    /// `focus_filter_idx` swap it with one of these
    more_filters: Vec<AutoFilter>,
    /// The rows that a filter on a large table keeps (the header row 0 and the data rows),
    /// in order. The grid scrolls over this list, so that it never walks all the rows of the
    /// table. Worked out with the hidden rows by `sync_filter_hidden`; empty when the shown
    /// sheet is not a large table.
    large_kept: Vec<u32>,
    /// The value list of the open filter window on a large table: (column, list, cut). It is
    /// counted once, not at every redraw, and dropped when the table or the filter changes.
    filter_vals_cache: std::cell::RefCell<Option<(u32, (Vec<(String, usize)>, bool))>>,
    /// The rows the filter hides are the ones the file (or the sheet) has; set when a file is
    /// opened or a sheet is shown, cleared by the first filter command (see `sync_filter_hidden`)
    filter_file_rows: bool,
    /// 開いている▼のパネル(列, 値の検索)。Esc で閉じる
    filter_panel: Option<(u32, Editor)>,
    /// 「データの入力規則」のパネル(本家の3タブのダイアログの形)
    dv_dlg: Option<DvDlg>,
    /// The UI font size (a scale applied to everything: the ribbon, the menus and the status
    /// bar. It is separate from the grid zoom, and it is saved in the settings, so the app
    /// opens at the same size next time)
    ui_scale: f32,
    /// 表の操作(書式・フィル・行列・結合・並べ替え)を戻すための控え。
    /// 入力欄の undo とは別 — **戻せない操作は事故のとき逃げ道が無い**。
    /// 1手 = シートの控えの束。普通の操作は1枚、Python の実行のように
    /// 複数シートに触るものは全部まとめて1手(どれでも1手で戻せる)。
    /// **どのシートの控えかを一緒に持つ** — シートを切り替えた後の undo が
    /// 別のシートへ他所の中身を書き戻す事故を防ぐ
    undo_stack: Vec<Vec<UndoStep>>,
    redo_stack: Vec<Vec<UndoStep>>,
    /// シートごとのカーソル・窓・固定(切り替えても場所を失わない)
    sheet_ui: Vec<(Pos, Pos, Option<Pos>)>,
    /// コピーの控え(起点, そのとき書いた TSV)。貼り付け時に系のクリップボードと
    /// 突き合わせ、一致すればアプリ内コピーとして式の参照をずらす
    clip: Option<(Pos, String)>,
    /// コピーの控え(セルそのもの)。形式を選択して貼り付け(値だけ・書式だけ)に使う
    clip_cells: Option<Vec<Vec<Option<Cell>>>>,
    /// The readings (furigana) of the cells in `clip_cells`, in the same layout
    clip_ph: Vec<Vec<Option<book::PhData>>>,
    /// コピーした範囲(シート, 左上, 右下)。破線の枠で見せる。Esc で消える
    clip_range: Option<(usize, Pos, Pos)>,
    /// The marked range was cut, not copied: the paste moves the cells (Euro-Office)
    clip_cut: bool,
    /// グリッド線(表の薄い線)を出す
    gridlines: bool,
    /// 数式バーの中身。IMEもここに来る(セルの入力は1本のテキスト編集)
    input: Editor,
    /// What the box was loaded with (`load_input`); a box that still holds it has not been typed in
    input_base: String,
    path: Option<PathBuf>,
    status: SharedString,
    /// The status text last seen by the drawing and when: the text stays on the status bar
    /// for a few seconds after a command, then the bar is empty as Euro-Office's
    pub(crate) status_seen: Option<(SharedString, std::time::Instant)>,
    /// 受け口の「押す」(press)で頼まれたリボンのボタンの id。受け口の処理の後で
    /// 画面の文脈を持つ所が `run_cmd` する(2026-09-09、リボンの点検用)
    pub press: Option<String>,
    /// Keystrokes asked for by the socket verbs `keys` and `type`: the loop in `rpc::start`
    /// sends them through the window's key dispatch, as real key presses
    pub keys: Option<Vec<gpui::Keystroke>>,
    /// True from the verb until the pump has dispatched the keystrokes
    pub keys_busy: bool,
    /// Tab remembers the column it started in (Euro-Office `lastTab`): the start column and the
    /// cell the last Tab moved to. Enter on that cell returns to the start column of the next row
    last_tab: Option<(u32, Pos)>,
    /// Set while Shift+Enter runs `a_enter`: the last step moves up instead of down
    enter_up: bool,
    notes: Vec<SharedString>,
    dirty: bool,
    /// 選んでいるリボンのタブ
    tab: usize,
    /// ファイルの全面ページから「戻る」ときのタブ
    prev_tab: usize,
    /// ボタンに乗っているときの名前(下のステータスバーに出す)
    hover_hint: Option<&'static str>,
    /// ファイルのページの右側(0=詳細情報 1=最近開いた)
    file_view: u8,
    /// The Print page of the File menu (`file_view` 6)
    print: Option<printpage::PrintView>,
    /// What the Print page tells the PDF writer for the next PDF (taken by the writer)
    pdf_opts: Option<printpage::PdfOpts>,
    /// 表示の倍率(表示タブのズーム。0.5〜2.0)
    zoom: f32,
    /// 数式バーを見せるか(表示タブ)
    show_formula_bar: bool,
    /// View > Always show toolbar. Off: only the tab row is shown, and a tab press opens the
    /// ribbon over the sheet until something else is pressed.
    show_toolbar: bool,
    /// The collapsed ribbon is open (a tab was pressed).
    tb_peek: bool,
    /// 行番号・列名の見出しを見せるか(表示タブ)
    show_headers: bool,
    /// **紙の切れ目を画面に見せる**(本家の改ページプレビューの破線)。
    /// 既定は消す — いつも出ていると帳票の罫線と紛れる
    pub(crate) show_breaks: bool,
    /// **改ページプレビューの表示か。** 紙の切れ目を出して少し縮めます
    /// (2026-08-30)。標準との切り替えはリボンの「表示」の段です
    pub(crate) page_preview: bool,
    /// 自動復旧の控えを取る間隔(秒)。0 なら取らない。
    /// **原本は上書きしない** — 別の場所に控えるだけ(io::write_recover)
    pub(crate) recover_secs: u64,
    /// CSV に書き出すときの文字コードと区切り。**日本の会計ソフトは
    /// まだ CP932 のものがある** — UTF-8 固定だと渡せない
    pub(crate) csv_kind: &'static str,
    /// The quick symbols of the ribbon menu (25, newest first, kept in settings.toml) and where
    /// the menu stands while it is open
    pub(crate) sym_quick: Vec<face::symbols::Recent>,
    pub(crate) sym_menu: Option<(f32, f32)>,
    /// 最近使った書体(新しい順・最大12)。書体の一覧の頭に出す
    pub(crate) recent_fonts: Vec<String>,
    /// 最後に控えを取った時刻
    pub(crate) recover_at: std::time::Instant,
    /// 0 の値を見せるか(表示タブ。消しても値は 0 のまま)
    show_zeros: bool,
    /// 画面を暗くする(インターフェイステーマ)。**セルは白のまま** —
    /// 画面と紙の一致を守る(writer の「紙は白のまま」と同じ考え)
    dark: bool,
    /// 自動で再計算するか(数式タブの「計算方法」。手動のときは F9)
    auto_calc: bool,
    /// 見張り(ウォッチウィンドウ)。(シート番号, セル)
    watch: Vec<(usize, Pos)>,
    /// **入力規則に合っていないセルの印**(2026-08-21 の D群)。(シート番号, セル)。
    ///
    /// 入力規則は*これから打つ字*を堰き止めますが、**先に入っていた値**や
    /// 貼り付けで入った値は素通りします。押したときに洗い出して丸で囲みます。
    /// もう一度押すと消えます(Excel は「マーク」と「クリア」の2つですが、
    /// 同じ物の入切なので1つにしました)。
    ///
    /// *ファイルには残しません。* その時の値を見た結果なので、開き直したら
    /// もう一度押す物です。
    dv_marks: Vec<(usize, Pos)>,
    /// The left panel (search and comments) and the right panel (cell settings).
    /// The View tab of the ribbon opens and closes them
    pub(crate) left_open: bool,
    pub(crate) right_open: bool,
    /// **端末のパネル**(表示 > ターミナル。2026-09-08)
    pub(crate) terminal: Option<gpui::Entity<term::TermView>>,
    pub(crate) terminal_open: bool,
    pub(crate) terminal_focus: bool,
    /// **Python を選んでいる最中の候補**(2026-09-04 発注者「デフォルトは、
    /// プロジェクトディレクトリーの .venv にして」)。開くときに1度だけ探します
    pub(crate) py_picking: Option<Vec<std::path::PathBuf>>,
    /// 右パネルのいまの面(0=セルの設定 1=図形と画像)
    /// **人が選んだフォルダ。** ファイルの置き場より強く見ます(2026-08-26)
    pub(crate) chosen_folder: Option<PathBuf>,
    /// 一覧でしている仕事(2026-08-26)。文章の画面と同じ4つ
    pub(crate) fl_job: Option<FlJob>,
    /// フォルダーパネルの木(展開と選択)。根は folder() と同期する
    pub(crate) fl_tree: ui::tree::Tree,
    /// パネルに焦点があるか。行を押すと移り、表を押すか Esc で戻る
    /// (2026-08-31 発注者決め)。真の間は ↑↓←→ と Enter が木に効く
    pub(crate) fl_focus: bool,
    pub(crate) right_face: u8,
    /// The colours of the font colour and fill colour buttons: the last one chosen (None = automatic or no fill)
    pub(crate) last_font_color: Option<String>,
    /// The place the Borders list was last used for (the main part of the button draws it)
    pub(crate) last_border: String,
    /// What the main part of the Superscript/Subscript button applies: "super" or "sub"
    /// (Euro-Office remembers the last choice; the first is Subscript)
    pub(crate) last_vert: &'static str,
    pub(crate) last_fill_color: Option<String>,
    /// Colours chosen with "More colors" (newest first, at most ten), shown in the palette
    pub(crate) recent_colors: Vec<String>,
    /// The search panel of the left card (Find and Replace) and whether its fields take the keys
    pub(crate) sp: crate::search::SearchPanel,
    pub(crate) sp_focus: bool,
    /// Left edge of the open sheet tab menu (pane coordinates), where the tab colour palette goes beside it
    pub(crate) sheet_menu_x: f32,
    /// **このファイルを開いてほしい**(2026-08-19。統合の段1)。
    ///
    /// 一覧でファイルを押されたときにここへ入れます。`officework` が毎回見て、
    /// 名前で行き先を決めて開きます。*同じウィンドウで開く*ための受け渡しで、
    /// 別のアプリを起こすわけではありません。
    ///
    /// **`embedded` が立っているときは種類を問わず全部ここに入ります。**
    pub open_request: Option<PathBuf>,
    /// **「開く」の窓を出してほしい**(統合の段3)。
    /// 埋め込みのときは Ctrl+O を自分で捌かず、ここに立てます
    pub open_dialog_request: bool,
    /// File > Search a folder was pressed: the app that embeds the editor opens its large dialog
    pub folder_search_request: bool,
    /// File > Download from Server / Upload to Server, or the folder panel's server entries,
    /// were pressed: the app that embeds the editor opens its dialog (`ui::serverdlg`)
    pub server_ask: Option<ui::serverdlg::Ask>,
    pub(crate) embedded: bool,
    /// Set when the view is a part of another program's window (src/part.rs):
    /// only the grid is drawn, sized by its parent. `None` in the application.
    pub(crate) part: Option<crate::part::Part>,
    /// 描画の道具(0=ペン 1=蛍光ペン 2=消しゴム)。writer と同じ形
    tool: Option<u8>,
    /// 描きかけの線(ドラッグ中)
    ink_cur: Option<Vec<(f32, f32)>>,
    /// A shape chosen in the Insert > Shape gallery that waits to be drawn on the sheet: the
    /// kind, its starting points, and the name for the status line
    shape_pending: Option<(&'static str, Vec<book::PathPoint>, &'static str)>,
    /// The rectangle that the pointer drags for that shape (start, current), in grid pixels
    shape_rubber: Option<((f32, f32), (f32, f32))>,
}

impl Calc {
    /// True while a text field of the File page (folder search, Print settings) takes the keys.
    /// Typing then belongs to that field alone: it must not start a cell edit or dirty the book.
    pub(crate) fn file_page_field(&self) -> bool {
        self.tab == 0 && (self.file_view == 6 && self.print.is_some())
    }
}

impl HasEditor for Calc {
    // 小さな入力のパネル(名前の定義など)が開いている間は、
    // 打鍵(IME含む)はそこへ
    fn editor(&mut self) -> &mut Editor {
        // The fields of the Print page of the File menu; keys go to a spare editor while no field has
        // the focus
        if self.tab == 0 && self.file_view == 6 && self.print.is_some() {
            let p = self.print.as_mut().unwrap();
            let i = p.focus.unwrap_or(5);
            return &mut p.eds[i];
        }
        // The macros dialog takes every key while it is open
        if let Some(d) = &mut self.macro_dlg {
            return d.editor_mut();
        }
        if let Some(ed) = &mut self.name_edit {
            return ed;
        }
        if let Some(a) = &mut self.fn_args {
            if !a.eds.is_empty() {
                let i = a.focus.min(a.eds.len() - 1);
                return &mut a.eds[i];
            }
        }
        if let Some(d) = &mut self.fn_dlg {
            return &mut d.search;
        }
        // 絞り込みつきの一覧(書体・入力規則)が開いている間は、打鍵はその検索欄へ
        if let Some(ed) = &mut self.pick_filter {
            return ed;
        }
        if let Some((_, ed)) = &mut self.filter_panel {
            return ed; // ▼のパネルの検索欄
        }
        if let Some(d) = &mut self.dv_dlg {
            return d.focused();
        }
        if let Some(f) = &mut self.form {
            let i = f.focused_ed();
            return &mut f.eds[i];
        }
        // 会話の欄に焦点があるとき(欄を押した後)は打鍵をそこへ。
        // **旗が立っている間だけ** — 開いているだけでは表の打鍵を奪わない
        if self.sp_focus {
            return match self.sp.field {
                1 => &mut self.sp.repl,
                2 => &mut self.sp.range,
                _ => &mut self.sp.find,
            };
        }
        match &mut self.prompt {
            Some((_, ed)) => ed,
            None => &mut self.input,
        }
    }
    fn editor_ref(&self) -> &Editor {
        // The folder-search and Print fields of the File page (the same order as `editor`)
        if self.tab == 0 && self.file_view == 6 && self.print.is_some() {
            let p = self.print.as_ref().unwrap();
            return &p.eds[p.focus.unwrap_or(5)];
        }
        if let Some(d) = &self.macro_dlg {
            return d.editor_ref();
        }
        if let Some(ed) = &self.name_edit {
            return ed;
        }
        if let Some(a) = &self.fn_args {
            if !a.eds.is_empty() {
                let i = a.focus.min(a.eds.len() - 1);
                return &a.eds[i];
            }
        }
        if let Some(d) = &self.fn_dlg {
            return &d.search;
        }
        if let Some(ed) = &self.pick_filter {
            return ed;
        }
        if let Some((_, ed)) = &self.filter_panel {
            return ed;
        }
        if let Some(d) = &self.dv_dlg {
            return d.focused_ref();
        }
        if let Some(e) = self.form_editor_ref() {
            return e;
        }
        if self.sp_focus {
            return self.sp_editor_ref();
        }
        match &self.prompt {
            Some((_, ed)) => ed,
            None => &self.input,
        }
    }
    /// 数学オートコレクト(`\alpha ` → `α `)。**掛けない所が3つある**:
    ///
    /// - `.py` の編集面 — `\alpha` は Python では別の意味を持つ綴りで、
    ///   置き換えたら台本が黙って壊れる
    /// - 式(`=` で始まる打ちかけ)— 式は**打った通りに残す**
    /// - 設定で切っているとき(既定は入。詳細設定で切れる)
    fn math_autocorrect(&self) -> bool {
        self.autocorrect
            && self.macro_dlg.is_none()
            && !self.editor_ref().text().starts_with('=')
    }
    fn on_autocorrect(&mut self, was: &str) {
        self.status =
            ui::tf!("turned_into_symbol_backspace", was).into();
    }
    fn on_edited(&mut self) {
        if self.form.is_some() {
            self.form_edited();
            return;
        }
        // 検索を打ち替えたら一覧の選択は先頭に戻す
        if let Some(d) = &mut self.fn_dlg {
            d.sel = 0;
        }
        // コンボの検索欄を打ち替えたら、絞り込み後の選択を先頭へ戻す
        if self.pick_filter.is_some() {
            self.pick_filter_edited();
        }
        // 引数を打ち替えたら結果の下見を計算し直す
        if self.fn_args.is_some() {
            self.fn_args_recalc();
        }
        // A key typed into the search panel makes the results again
        if self.sp_focus {
            self.sp_edited();
        }
        // パネル・小窓・名前ボックス・コンボの検索欄への打鍵は文書を変えない
        if !self.file_page_field() && !self.sp_focus && self.prompt.is_none() && self.name_edit.is_none()
            && self.fn_dlg.is_none() && self.fn_args.is_none()
            && self.filter_panel.is_none() && self.dv_dlg.is_none() && self.form.is_none()
            && self.pick_filter.is_none()
        {
            self.dirty = true;
            // 式の直入力の支援: 打ちかけの関数名の補完一覧と、引数のヒント
            self.formula_assist();
        }
    }
}


impl Drop for Calc {
    fn drop(&mut self) {
        // 置きっぱなしのロックは他の人の警告になってしまう。最後の保険
        self.release_lock();
    }
}

/// ポイント編集でつまめる取っ手の種類。
#[derive(Clone, Copy, PartialEq)]
enum PtHandle {
    /// 頂点そのもの
    Vertex,
    /// 手前から入る曲線の制御点
    CtrlIn,
    /// 次へ出る曲線の制御点
    CtrlOut,
}

/// カスタムプロパティの型の選び(画面の言葉と `CustomVal` の間)。
/// **知らない型は選べない** — 読んだだけの `Other` はここに無い
#[derive(Clone, Copy, PartialEq)]
enum PropKind {
    Text,
    Number,
    Date,
    Bool,
}

impl PropKind {
    /// The kind from what was typed: its name in the language of the screen, in English or in
    /// Japanese. Anything else, and nothing, is text.
    fn parse(t: &str) -> Self {
        let t = t.trim().to_lowercase();
        for k in [Self::Number, Self::Date, Self::Bool] {
            if t == k.label().to_lowercase() {
                return k;
            }
        }
        match t.as_str() {
            "数" | "数値" | "number" => Self::Number,
            "日付" | "date" => Self::Date,
            "はい・いいえ" | "はい/いいえ" | "はい" | "真偽" | "yes/no" | "yes-no" | "yes" => Self::Bool,
            _ => Self::Text,
        }
    }

    /// Whether a typed value of a yes/no property means yes. The words of the screen's label
    /// ("Ja/Nein") count too.
    fn is_yes(t: &str) -> bool {
        let t = t.trim().to_lowercase();
        let own = Self::Bool.label().to_lowercase();
        let own = own.split(['/', '・', '-']).next().unwrap_or_default().trim().to_string();
        t == own || matches!(t.as_str(), "はい" | "yes" | "true" | "1" | "○")
    }

    /// 画面に出す言葉。**印は literal に付ける** — `ui::t!` は文言の門番が
    /// 走査できる形しか受けない(鍵=日本語の文そのもの)
    fn label(self) -> &'static str {
        match self {
            Self::Text => ui::t!("character"),
            Self::Number => ui::t!("number"),
            Self::Date => ui::t!("date"),
            Self::Bool => ui::t!("yes_no"),
        }
    }
}

/// **アプリを起動する。** `main.rs` はこれを呼ぶだけです
/// (2026-08-19 に切り出しました。1つのウィンドウに表と文章の両方を
/// 載せるには、バイナリではなくライブラリである必要があります)。
/// **式から呼ぶ Python の関数(`funcs/*.py`)を読み直す。**
///
/// 置き場が変わっていれば真を返します。ブックを開く前に呼ばないと、
/// `=集計(A1)` が UDF だと分からず `#NAME?` になります。
///
/// *統合アプリが呼びます* — 前はここの `run()` の中でだけ呼んでいて、
/// **配っている aiseed-office では UDF が1つも効きませんでした**
/// (2026-08-21 に実機で確かめた)。
pub fn refresh_udfs_if_changed() -> bool {
    crate::py::refresh_udfs_if_changed()
}

/// **`funcs/*.py` の見張りを始める。** 置き場が変われば計算し直します。
/// 表の画面を1つ作るたびに呼びます
pub fn start_udf_watch(view: Entity<Calc>, cx: &mut gpui::App) {
    start_key_pump(view.downgrade(), cx);
    crate::py::start_udf_watch(view, cx);
}

/// Sends the keystrokes asked for by the socket verbs `keys` and `type` through the window's key
/// dispatch, as real key presses (every 30 ms; it ends with the sheet). It runs for the app's own
/// window and for the sheets inside the combined app alike.
fn start_key_pump(view: gpui::WeakEntity<Calc>, cx: &mut gpui::App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
        let Ok(keys) = view.update(cx, |c, _| c.keys.take()) else { break };
        let Some(keys) = keys else { continue };
        let _ = cx.update(|app| {
            if let Some(win) = app.windows().into_iter().next() {
                let _ = win.update(app, |_, window, app| {
                    for k in keys {
                        window.dispatch_keystroke(k, app);
                    }
                });
            }
        });
        let _ = view.update(cx, |c, _| c.keys_busy = false);
    })
    .detach();
}

pub fn run() {
    let arg = std::env::args().nth(1).map(PathBuf::from);
    application().with_assets(ui::Icons).run(move |cx: &mut App| {
        ui::init_text_rendering(cx);
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(font_data())])
            .expect("フォント登録");
        // The shared key table plus calc's own, with key.* in settings.toml on top. Lines that
        // could not be read are reported in the status bar after startup (ui::key_warnings, so
        // nothing is dropped silently).
        // **Pass the current language to the engine** (2026-08-26). The default font and size
        // depend on the language, so forgetting this makes it come out with the Japanese
        // defaults.
        ui::init_language();
        cx.bind_keys(ui::bindings_for("calc", "jo_sheet"));
        // **JO_KEYLOG=1 で打鍵と行き先を書き出す。** 「鍵が束縛に届いた」と
        // 「受け口が動いた」は別物で、前者だけ見て入れたつもりになると
        // キーの嘘になる(2026-08-10 に7つやった)。ここで見えるのは前者
        // まで — 効いたかどうかは tools/key_check.py で中身を見ること
        if std::env::var("JO_KEYLOG").is_ok() {
            std::mem::forget(cx.observe_keystrokes(|e, _, _| {
                eprintln!("KEY {} -> {:?}", e.keystroke, e.action.as_ref().map(|a| a.name()));
            }));
        }
        // 前に閉じたときの姿で開く。控えが無ければ既定の大きさで中央に
        let saved = ui::winstate::load("calc");
        let bounds = match saved {
            Some(st) => Bounds::new(gpui::point(px(st.x), px(st.y)), size(px(st.w), px(st.h))),
            None => Bounds::centered(None, size(px(1060.0), px(820.0)), cx),
        };
        let wb = if saved.is_some_and(|st| st.maximized) {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        };
        let arg2 = arg.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(wb),
                ..Default::default()
            },
            move |window, cx| {
                // plugins の関数の名前を先に登録簿へ — ブックを開く前に
                // 揃っていないと `=集計(A1)` が UDF だと分からない
                crate::py::refresh_udfs_if_changed();
                let view = cx.new(|cx| Calc::new(arg2.clone(), cx));
                // Python(aiseed-office)の受け口。この機械の中だけのユニックス
                // ソケット(Windows には無い — mod rpc の注記)
                #[cfg(unix)]
                crate::rpc::start(view.clone(), cx);
                // plugins の関数を呼んでいるセルを裏で計算し続ける見張り
                crate::py::start_udf_watch(view.clone(), cx);
                window.focus(&view.focus_handle(cx), cx);
                // 動かす・伸ばすたびに控える — 閉じる経路が何本あっても漏れない。
                // 全画面は控えない(次も全画面で開くと出口が分かりにくい)
                view.update(cx, |_, cx| {
                    cx.observe_window_bounds(window, |_, window, _| {
                        let wb = window.window_bounds();
                        if matches!(wb, WindowBounds::Fullscreen(_)) {
                            return;
                        }
                        let b = wb.get_bounds();
                        ui::winstate::save("calc", ui::winstate::WinState {
                            x: f32::from(b.origin.x),
                            y: f32::from(b.origin.y),
                            w: f32::from(b.size.width),
                            h: f32::from(b.size.height),
                            maximized: matches!(wb, WindowBounds::Maximized(_)),
                        });
                    })
                    .detach();
                });
                // Closing from the window manager (Alt+F4) asks as Quit does. With unsaved changes,
                // a document without a name included, the window stays and the question is shown;
                // `request_quit` itself closes a new document that is still empty
                let v = view.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    let quit_now = v.update(cx, |this, cx| {
                        this.commit();
                        if this.dirty {
                            this.request_quit(cx);
                            false
                        } else {
                            this.release_lock();
                            true
                        }
                    });
                    if quit_now {
                        cx.quit();
                    }
                    quit_now
                });
                // **自動復旧の控え。** 30秒ごとに見て、変更があって
                // 間隔を過ぎていれば控える。原本は上書きしない
                {
                    let v = view.clone();
                    cx.spawn(async move |cx| {
                        loop {
                            // 見に行く間隔は控えの間隔より細かく(短い設定を
                            // 待たせない)。ただし毎秒は回さない
                            let poll = v
                                .update(cx, |c: &mut Calc, _| c.recover_secs.clamp(5, 30));
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(poll))
                                .await;
                            let due = v.update(cx, |c: &mut Calc, _| {
                                c.recover_secs > 0
                                    && c.dirty
                                    && c.recover_at.elapsed().as_secs() >= c.recover_secs
                            });
                            if due {
                                v.update(cx, |c: &mut Calc, cx| c.write_recover(cx));
                            }
                        }
                    })
                    .detach();
                }
                if std::env::var_os("JO_SELFTEST").is_some() {
                    // 画面が実際に動くかの自己診断: B列の幅を1秒ごとに広げ狭めし、
                    // 15秒で自動終了する。**操作は要らない** — 見ているだけで、
                    // 「モデルは動くのに画面が止まる」疑いを切り分けられる
                    let v = view.clone();
                    cx.spawn(async move |cx| {
                        for i in 0..15u32 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(1000))
                                .await;
                            v.update(cx, |c, cx| {
                                let w = if i % 2 == 0 { 20.0 } else { 5.0 };
                                let bs = c.book.col_basis;
                                c.book.sheets[0].set_col_xlsx(1, w, &bs);
                                eprintln!("tick {}", i + 1);
                                c.status = ui::tf!("self_test_15_column", i + 1, w)
                                .into();
                                cx.notify();
                            });
                        }
                        cx.update(|cx| cx.quit());
                    })
                    .detach();
                }
                view
            },
        )
        .unwrap();
        cx.activate(true);
    });
}

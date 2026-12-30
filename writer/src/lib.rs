//! writer — docx互換のワープロ。calc とは**別のソフト**。
//!
//! 一つの巨大なスイートにしない。文書は writer、表計算は calc。
//! 共有するのは書式(docx/xlsx)と核(typeset)、そして入力の結線(ui)だけ。
//!
//! **マクロは無い。** 文書の中に実行コードを置かないので、
//! 「開く=実行」という攻撃経路が最初から存在しない。
//!
//!   writer            空で開く
//!   writer 文書.docx  その文書を開く
//!
//! 打てる: 日本語(IME)・BackSpace/Delete・矢印・Shift+矢印で選択・Ctrl+A・
//!         Enter で改段落・Ctrl+Z/Ctrl+Shift+Z・Ctrl+S 保存・Ctrl+O 開く

pub(crate) use std::ops::Range;
pub(crate) use std::path::PathBuf;

pub(crate) use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, SharedString, UTF16Selection, Window,
    WindowBounds, WindowOptions,
};
pub(crate) use gpui_platform::application;
pub(crate) use typeset::{Align, Document, Editor, ListKind, Sheet as Page};
pub(crate) use ui::{handler, ribbon, HasEditor};

/// 画面の 1mm。**96dpi 固定**(機械の実 dpi は読まない — 発注者確定
/// 2026-08-14)。紙は物理で決まり PDF は 72dpi の pt で出るので、画面だけ
/// 機械ごとに動かすと印刷と合わせられない。calc の util::cell_font_px と
/// 同じ筋(pt→px は 96/72)。実寸で見たいときは拡大で合わせる
const PX_PER_MM: f32 = 96.0 / 25.4;
/// The space between two pages on the screen in px: Euro-Office's `viewBetweenPagesVer` and
/// `viewBetweenPagesHor` (HtmlPage.js), the same at every zoom
const PAGE_GAP_PX: f32 = 20.0;

/// The caption number prefix ("図 "). The one place that takes the text we insert
/// and the text we search for from the same template.
///
/// We insert a number with `ui::tf!("figure", n)`, and when we decide the next number
/// or build a table of figures we check whether the paragraph starts with this prefix.
/// The template is translated (German "Abbildung {}", Korean "그림 {}"), so if the
/// search side hard-coded the Japanese "図 " it would never match in any other
/// language: every figure would come out as number 1 and the table of figures would
/// be empty. Cutting the part before the placeholder out of the same key `"図 {}"`
/// leaves no room for the two sides to disagree.
///
/// If a translation puts the placeholder first ("{} 図"), the prefix comes out empty.
/// `strip_prefix` always succeeds on an empty prefix, so in that case we fall back to
/// the Japanese form.
pub(crate) fn caption_head() -> &'static str {
    let head = ui::t!("figure").split("{}").next().unwrap_or("");
    if head.is_empty() { "図 " } else { head }
}

/// 表の図表番号(「表 n」)の頭。`caption_head` と同じ作法
pub(crate) fn table_caption_head() -> &'static str {
    let head = ui::t!("table_caption").split("{}").next().unwrap_or("");
    if head.is_empty() { "表 " } else { head }
}

/// gpui の文字は行の高さが既定で黄金比(1.618×文字サイズ)なので、
/// グリフは div の頭から余白の半分ぶん下に描かれる。自前で引く線
/// (変換の下線・下線・取り消し線・蛍光ペン)はそのぶん下げて
/// グリフの実位置に合わせる — 合わせないと下線が文字を横切る
const HALF_LEADING: f32 = 0.309; // (1.618 - 1) / 2
const SIZE_PT: f32 = 10.5;
/// **行の高さはエンジンが決めます**(画面と紙と PDF で1つ)
use typeset::LINE_MM;

/// いま編集しているもの。本文か、表のセルか。
/// **A point in the document on the screen**: which text (the body, or one
/// table cell by table, row and column) and the byte in it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextPoint {
    pub cell: Option<(usize, usize, usize)>,
    pub byte: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Body,
    Cell { table: usize, row: usize, col: usize },
}

/// ボタンの箱の控え(id → x, y, 幅, 高さ)。点検の道具が読みます。
type ButtonBox =
    std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, (f32, f32, f32, f32)>>>;

/// 一覧でしている仕事(2026-08-26)。
///
/// **プロジェクトのパネルは、ファイル管理の道具と同じことができないと
/// いけません**(発注者)。作る・名前を変える・消すの3つです。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FlJob {
    /// 新しいフォルダ(打つのは名前)
    NewFolder,
    /// 新しい文書(打つのは名前)
    NewDoc,
    /// 名前を変える(打つのは新しい名前)
    Rename(std::path::PathBuf),
    /// 消す(打つ物はなく、Enter で消します)
    Delete(std::path::PathBuf),
    /// 脚注の文を打つ(中身は注の id)。一覧の仕事ではありませんが、
    /// 「見出し+1行の欄」の形が同じなので、この欄を使います
    Footnote(String),
}

pub struct Writer {
    /// Identity of this document tab for the sockets of its macros (see `ops::next_tab_id`)
    tab_id: u64,
    focus: FocusHandle,
    doc: Document,
    /// **1つのファイルに入っている他の文書**(2026-08-19 発注者「同時に
    /// 送付する請求書の原稿をまとめて保存する」)。
    ///
    /// いま見ている物は `doc` にあり、ここの `doc_at` 番目は空の置き場に
    /// なっています。切り替えるときに入れ替えます — こうすると `self.doc`
    /// を見ている 166 箇所をそのまま残せます
    docs: Vec<Document>,
    /// いま見ている文書は何枚目か
    doc_at: usize,
    /// **このファイルを開いてほしい**(2026-08-19。統合の段1)。
    ///
    /// 一覧でファイルを押されたときにここへ入れます。`officework` が毎回見て、
    /// 名前で行き先を決めて開きます。*同じウィンドウで開く*ための受け渡しで、
    /// 別のアプリを起こすわけではありません。
    ///
    /// **`embedded` が立っているときは種類を問わず全部ここに入ります。**
    /// 前は「表だけ渡し、文書は自分で開く」と半分ずつ持っていましたが、
    /// 開く物の持ち主が aiseed-office になったので、頼み方を1本にしました。
    pub open_request: Option<PathBuf>,
    /// **「開く」の窓を出してほしい**(統合の段3)。
    ///
    /// 埋め込みのときは Ctrl+O を自分で捌かず、ここに立てます。
    /// どの編集画面で開くかは名前で決まるので、**選ぶ窓は aiseed-office が出す**の
    /// が筋です — 文章の画面から表を選べないと、使う人には理由が分かりません。
    pub open_dialog_request: bool,
    /// File > Search a folder was pressed: the app that embeds the editor opens its large dialog
    pub folder_search_request: bool,
    /// File > Download from Server / Upload to Server, or the folder panel's server entries,
    /// were pressed: the app that embeds the editor opens its dialog (`ui::serverdlg`)
    pub server_ask: Option<ui::serverdlg::Ask>,
    /// **`officework` の中に埋め込まれているか**(2026-08-19。統合の段1)。
    ///
    /// 立っていると、一覧のクリックは自分で開かず `open_request` に置きます。
    /// 単体で起動したときは寝ているので、今までどおり自分で開きます —
    /// **単体の writer の振る舞いは変わりません**。
    /// **検索の範囲**(2026-08-20 発注者「検索には3種類必要です」)。
    /// 偽=この文書だけ / 真=このファイル(中の全部の文書)。
    /// フォルダ全体は別の道(`find_in_folder`)です
    /// **数学オートコレクト**(`\alpha` → α)を掛けるか。
    /// 器は settings.toml の `math_autocorrect`(calc と同じ1つの綴り)
    autocorrect: bool,
    find_file: bool,
    embedded: bool,
    /// **開いている他のファイル**(2026-08-19)。いま見ている物は
    /// `Writer` の欄にあり、ここの `file_at` 番目は空の置き場です
    files: Vec<OpenFile>,
    /// いま見ているファイルは何枚目か
    file_at: usize,
    ed: Editor,
    page: Page,
    path: Option<PathBuf>,
    status: SharedString,
    /// 受け口の「押す」(press)で頼まれたリボンのボタンの id。受け口の処理の後で
    /// 画面の文脈を持つ所が `run_cmd` する(2026-09-09、リボンの点検用)
    pub press: Option<String>,
    notes: Vec<SharedString>,
    dirty: bool,
    /// マウスでドラッグ選択の途中か(押した位置から離すまで選択を伸ばす)
    drag_select: bool,
    /// Where the press that started a drag landed, in any target
    /// ([`TextPoint`]). A drag that leaves that target becomes a [`Self::extent`]
    pressed: Option<TextPoint>,
    /// **A selection that runs across the body and table cells** (anchor,
    /// focus), in reading order on the screen. The body and every cell are
    /// edited as separate texts, so a drag from a heading into the tip text
    /// of the business plan e22e6b47 could select only the heading
    /// (2026-09-23). It is drawn and copied; typing or a click clears it
    extent: Option<(TextPoint, TextPoint)>,
    /// The x (mm on the paper) the caret keeps while Up and Down take it through shorter
    /// lines, with the place the last such move put it
    goal_x: Option<(f32, TextPoint)>,
    /// The match of the search in a footnote or endnote, which is marked and not edited: the
    /// place and the bytes
    find_note: Option<(findall::Place, usize, usize)>,
    /// The paragraph picked by three clicks: deleting that selection takes its mark too
    para_picked: Option<(Target, std::ops::Range<usize>)>,
    /// 右クリックのメニュー(出ている場所。編集領域の px)
    menu_at: Option<(f32, f32)>,
    /// The list or the calendar of the form field with the caret (see `formfield.rs`)
    form_pop: Option<formpop::FormPop>,
    /// The window y of the top of the area the context menu is placed in
    menu_origin_y: f32,
    /// Colours chosen in the More colors window, newest first
    recent_colours: Vec<String>,
    /// What the colour picker keeps between frames
    pal_state: std::rc::Rc<ui::colordlg::PickerState>,
    /// The item of the context menu whose submenu is open
    menu_sub: Option<SharedString>,
    /// 選んでいるリボンのタブ
    tab: usize,
    /// 画面に使う書体名(文書の指定に従う)
    font_name: SharedString,
    /// 画面の倍率。**紙は変わらない** — 見る大きさだけの話
    zoom: f32,
    /// 縦のスクロール(紙の座標 mm)。0 が紙の頭
    scroll_mm: f32,
    /// Horizontal scroll of the document area in px, used only while the
    /// page is wider than the area (see `pagebox.rs`)
    scroll_x_px: f32,
    /// The ribbon's paragraph styles gallery and its "more" panel are open
    gallery_open: bool,
    /// The Header & Footer tab of the ribbon is the one shown (it comes with the editing of a
    /// header or footer), and whether the last frame saw that editing
    hf_ribbon: bool,
    hf_seen: bool,
    /// The format painter's copy, while it waits for a selection
    painter: Option<painter::Painter>,
    /// The highlight pen (Euro-Office's pressed Highlight Color button): the colour it paints
    /// the next selections with, `none` for no fill
    pen: Option<String>,
    /// The left mouse button went down in the text (so that its release may be the end of a
    /// selection for the pen, and not the release of a press on a button)
    text_press: bool,
    /// The colour each of the colour buttons applies when the icon is pressed (the last one chosen
    /// in its list), by list id: `sp-fontcolor` (`auto` too), `sp-highlight`, `sp-paracolor`
    last_colour: std::collections::HashMap<&'static str, String>,
    /// The width (pt), the colour (`None` is automatic) and the kind of the last border chosen
    /// from the Borders list: the pen of the next border, and what the button itself repeats
    bd_width: f32,
    bd_colour: Option<[u8; 3]>,
    bd_last: &'static str,
    more_open: bool,
    /// The drop-downs open at the last press / last frame (see `popups.rs`)
    pop_press: Option<popups::PopState>,
    pop_prev: popups::PopState,
    /// Which scroll bars the last frame drew (vertical, horizontal)
    bars_on: std::cell::Cell<(bool, bool)>,
    vbar_state: std::rc::Rc<ui::scrollbar::BarState>,
    hbar_state: std::rc::Rc<ui::scrollbar::BarState>,
    /// **画面に出しているセクション**(用紙の変わり目で区切った束の番号)。
    /// Word の文書は節ごとに用紙を変えられます。Excel のシートと同じで、
    /// 画面はいつも 1 つのセクションだけを見せ、下のタブで選びます
    sect_view: usize,
    /// カーソルを描くか。530 ミリ秒ごとに入れ替えて点滅させます
    /// (2026-08-17 発注者「カーソルは点滅すべきでは」)。
    /// 打っている間は消しません — 消えると打ち間違いに気づきにくくなります
    caret_on: bool,
    /// 編集領域の高さ(px)。描画のたびに実測し、キャレット追従に使う
    view_h_px: f32,
    /// いま編集しているもの。**Editor は常にこの対象の文章を持つ**
    target: Target,
    /// 編集記号(段落記号・空白)を見せるか
    show_marks: bool,
    /// Whether the edges of table cells that have no border are drawn as dashed lines on the
    /// screen (Euro-Office's "Hidden table borders"; on by default, as there)
    show_table_lines: bool,
    /// ルーラー(mm の目盛り)を見せるか
    ruler: bool,
    /// Where the horizontal ruler's top left corner was in the window at the last frame
    ruler_org: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    /// The marker, tab stop or margin edge being dragged on the ruler
    ruler_drag: Option<rulerdrag::Drag>,
    /// The type of tab stop that a click on the ruler adds (the corner box cycles it)
    ruler_tab: ui::ruler::TabKind,
    /// The unit of the rulers (settings.toml `ruler_unit` = "cm", "pt" or "inch")
    ruler_unit: ui::ruler::Unit,
    /// Where pictures of an `.adoc` or `.md` are loaded from (settings.toml `image_from`); read
    /// at start, changed on the Advanced settings page, used for documents opened afterwards
    image_from: typeset::adoc::ImageFrom,
    /// The web pictures of the document just opened that wait to be fetched: the value of
    /// `opened` it belongs to, and the addresses. `web_start` takes it (see src/doc.rs)
    pub(crate) web_job: Option<(u64, Vec<String>)>,
    /// 行番号を見せるか(見え方だけ。文書は変わらない)
    /// コメントの印と一覧を見せるか(見え方だけ)
    show_comments: bool,
    /// **いま開いている一覧**(2026-08-22 に旗4つから1つにしました)。
    ///
    /// 中身は `一覧を描く` に渡す鍵そのもの — `"fontname"` / `"fontsize"` /
    /// `"parastyle"` / `"inssymbol"`。`None` なら何も開いていません。
    ///
    /// 前は `font_list` / `size_list` / `style_list` / `symbols` の4つの
    /// bool でした。**同時に2つは立たない**のに4つあったので、開くたびに
    /// 残り3つを倒す行が要り、53 か所に散っていました。1つにすると
    /// 「倒し忘れ」がそもそも書けません。
    open_list: Option<&'static str>,
    /// The Symbol window (non-modal) and the quick symbols of the ribbon menu
    pub(crate) sym: Option<crate::symbols::SymWin>,
    pub(crate) sym_quick: Vec<face::symbols::Recent>,
    /// **一覧の中で選んでいる位置**(↑↓ の相手)。表の画面と同じ持ち方です
    pick_sel: usize,
    /// The arrow keys have chosen a row of the open list (else no row is highlighted)
    pick_kbd: bool,
    /// The note of the search panel after Replace All: the term searched and the number replaced
    find_replaced: Option<(String, usize)>,
    /// Scroll state of the open drop-down list (arrow keys keep the selected row in view)
    list_scroll: ui::picklist::Scroll,
    /// 挿す表の大きさ(行, 列)。打った数がここに入ります
    table_size: (usize, usize),
    /// **書体の一覧の絞り込み。** 打つほど減ります。表の画面に前からある形で、
    /// これが無いと 24 件で切るしかありませんでした(25件目から選べない)
    font_filter: Option<Editor>,
    /// ダークモード(紙以外を暗く。文書は変わらない)
    dark: bool,
    /// **自動復旧の控えを取る間隔(秒)。** 0 なら取りません
    /// (2026-08-21 の B-3。表にしかありませんでした)
    pub(crate) recover_secs: u64,
    /// 最後に控えを取った時刻
    pub(crate) recover_at: std::time::Instant,
    /// The text size of the user interface. The owner decided on 2026-08-21 that both
    /// apps should be able to do this. The ribbon, the tab row, the status bar,
    /// the panels and the file page all follow it. The paper does not change: the size
    /// of the paper is what `zoom` controls, while this is about how the screen is set
    /// up. It works the same way as in the spreadsheet app.
    pub(crate) ui_scale: f32,
    /// 画像の実体 → gpui の画像(作り直すと毎フレーム復号されるため控える)
    image_cache: std::collections::HashMap<usize, std::sync::Arc<gpui::Image>>,
    /// Shapes the document carries in its docx (floating and inline
    /// drawings), placed by the paper side after the layout; drawn like
    /// `doc.shapes` but never picked or edited (2026-09-20)
    foreign: Vec<typeset::DocShape>,
    /// The sheet as laid out, before `refresh_hf` stacks the pages for the
    /// screen; the last layout's copy goes into `page_src`
    page_flat: Option<typeset::Sheet>,
    /// The lines of `page` as they were before the page number fields of the body were worked
    /// out (and how many lines the sheet had): put back when the numbers are worked out again
    page_nums: Option<(usize, Vec<(usize, typeset::Cells)>)>,
    /// What `refresh_hf` paginated (the paper and the pagination of the unfolded sheet), for the pages made from that sheet
    flat_pagination: Option<(paper::Paper, std::sync::Arc<paper::Pagination>)>,
    /// The same pagination, kept while the sheet is shown ([`Writer::sheet_pagination`])
    pages_made: Option<std::sync::Arc<paper::Pagination>>,
    /// What the screen's page pictures and the PDF are made from, kept by the
    /// last layout (`paper::page_leaves`, docs/design/display-as-picture.ja.adoc)
    pub(crate) page_src: Option<paper::PageSource>,
    /// What the last layout leaves for the next one (src/incr.rs)
    pub(crate) lay_cache: Option<incr::LayCache>,
    /// How many layouts took the blocks of the last one (for the tests)
    pub(crate) lay_incremental_runs: usize,
    /// The page the last layout used (the first section's, for a docx)
    laid_page: typeset::PageSetup,
    /// Counts layouts, so the page pictures know when to be made again
    layout_gen: u64,
    /// The pages and their pictures made for `pic_gen` (src/pages.rs)
    pic_gen: u64,
    /// The handwritten strokes the pages were made with: (strokes, points). A change makes the pages again
    pic_ink: (usize, usize),
    pic_leaves: Option<std::sync::Arc<Vec<paper::pdfw::Leaf>>>,
    /// The pages `pic_leaves` holds the content of; `None` is all of them
    pic_have: Option<std::collections::BTreeSet<usize>>,
    /// A page picture out of the window was left as it was in the last frame; it is drawn again
    pic_stale: bool,
    /// When the document was last laid out
    lay_at: std::time::Instant,
    /// What the faces of the last layout are, mixed into the fingerprint of a page's picture
    pic_faces_key: u64,
    /// The fingerprint of the leaf each picture in `pic_cache` was drawn from
    pic_fp: std::collections::HashMap<(usize, u32), u64>,
    /// What each picture in `pic_cache` draws, to draw again only the part that changed
    pic_items: std::collections::HashMap<(usize, u32), paper::raster::Items>,
    pic_cache: std::collections::HashMap<(usize, u32), std::sync::Arc<gpui::RenderImage>>,
    /// A page picture drawn for the rows in view only, after a key that moved most of the page:
    /// the picture, the fingerprint of the leaf it shows and the rows it was drawn for (mm from
    /// the top of the page). It is shown until the page is drawn whole a moment after the key;
    /// `pic_cache` keeps the whole picture it was made from
    pic_part: std::collections::HashMap<(usize, u32), (std::sync::Arc<gpui::RenderImage>, u64, (f32, f32))>,
    /// Page pictures to give back to the GPU at the next draw
    pub(crate) pic_drop: Vec<std::sync::Arc<gpui::RenderImage>>,
    /// The faces of the last layout, made ready to draw its pages
    pub(crate) pic_faces: Option<paper::raster::Faces>,
    /// An .adoc edited as its text beside its pages (src/code.rs)
    pub(crate) code: Option<code::CodeView>,
    /// Counts the files put in place, so `open` can tell a file that could
    /// not be opened from one that was
    pub(crate) opened: u64,
    /// A docx is shown only when `docx_view_only = "1"` is in settings.toml
    /// (a docx opens for editing by default). It acts as read-only protection
    /// that is not written into the file
    pub(crate) view_only: bool,
    /// Whether an .adoc opens as its text beside its pages. From
    /// settings.toml (`adoc_code`); the tests start with it off, as most of
    /// them edit an .adoc on its pages
    pub(crate) code_open: bool,
    /// Font files the layout resolved for this document, waiting to be
    /// registered with the screen's text system (name, bytes); the names
    /// already registered. Word's own fonts live in its app bundle and are
    /// not system fonts, so the screen drew them with a substitute
    fonts_pending: Vec<(String, Vec<u8>)>,
    fonts_added: std::collections::HashSet<String>,
    /// Faces registered for the style thumbnails of the ribbon gallery (their fonts may not
    /// be used in the document)
    /// The cell of the table menu under the pointer (rows, columns; 0 when none)
    tbl_hover: (usize, usize),
    /// The word count menu of the status bar is open
    wc_open: bool,
    thumb_fonts: std::cell::RefCell<std::collections::HashSet<String>>,
    /// 組版に使うフォントの実体。**文書の書体に従う**(開くたびに引き直す)
    font_bytes: std::sync::Arc<Vec<u8>>,
    /// 用紙。**文書の設定に従う**(既定 A4・余白20mm)
    pg: typeset::PageSetup,
    /// **リボンのボタンの場所**(id → 窓の中の x, y, 幅, 高さ)。描くたびに書く。
    ///
    /// 使い道は**実機の点検だけ**(tools/writer_shot.py)。calc には rpc の
    /// `{"cmd":"ribbon"}` があるが writer には受け口が無く、座標を目分量で
    /// 当てて何度も外した(2026-08-16。3回外し、外した拍子に発注者の打鍵まで
    /// 拾った)。**網は開けない** — 環境変数 `OFFICEWORK_UI_DUMP` が指す
    /// ファイルへ書き出すだけで、既定では何も起きない
    btn_box: ButtonBox,
    /// 前に書き出した中身(同じなら書かない — 毎フレーム書くのは無駄)
    ui_dump_last: std::cell::RefCell<String>,
    /// **右パネルが実際に描いた面**(点検用。状態と食い違ったら分かる)
    rp_drawn: std::cell::Cell<u8>,
    /// **窓の論理の大きさ**(点検用)。物理との比が倍率 —
    /// 道具が目分量で当てると半分の位置を押す(2026-08-17 に踏んだ)
    win_wh: std::cell::Cell<(f32, f32)>,
    /// Set when the view is a part of another program's window (src/part.rs):
    /// only the pages are drawn, sized by their parent. `None` in the application.
    pub(crate) part: Option<part::Part>,
    /// The page pane as last laid out (x, y, width, height); a part takes its
    /// size from it
    pub(crate) pane_box: std::cell::Cell<(f32, f32, f32, f32)>,
    /// The view's root as last drawn (x, y, width, height, in the window's
    /// coordinates). A part with a ribbon starts where its control does, not at the
    /// window's top-left corner: the places of the ribbon's buttons are noted
    /// relative to it, and the room of drop-downs and dialogs is its size.
    pub(crate) root_box: std::rc::Rc<std::cell::Cell<(f32, f32, f32, f32)>>,
    /// The candidate window position the platform was last told about (None
    /// while the view has no keyboard focus). It is told again only when the
    /// caret moves, the view gets the keyboard, or the user clicks: asking
    /// fcitx5 on every frame ends a composition
    pub(crate) ime_told: std::cell::Cell<Option<Bounds<gpui::Pixels>>>,
    /// **ネイティブ文書(.adoc)を開いている**(2026-08-16)。
    /// 中身は意味だけで、見た目は [`Self::theme`] が持つ。false は互換
    /// (docx)— 直接書式が本文に入っている、今までの文書
    native: bool,
    /// The document was read from an odt (or written as one): its paragraphs and runs hold
    /// what the odt said, so an odt is written from them as they are
    odt_source: bool,
    /// The untitled document is a Markdown one: Save proposes `.md`
    new_md: bool,
    /// The .doc file this document was read from. A .doc is never written, so the document
    /// has no path; Save and Save As propose the same name with `.docx` in the same folder.
    /// Cleared when another file is opened and by New
    doc_hint: Option<std::path::PathBuf>,
    /// The files read with faulty parts in this view (`damaged.rs`): Save asks for a name
    /// for such a document, and none of these files is written over
    damaged: Vec<ops::Damaged>,
    /// The file of this view as it was last read or written here: a save asks before it writes
    /// over what another program put there since, and carries over the parts of this one
    seen: Option<ops::Seen>,
    /// The file an untitled document was opened from (a .doc or a template). The title and the
    /// tab show its name while `path` is empty; it is never a place to save to.
    shown_src: Option<std::path::PathBuf>,
    /// いま効いているテンプレート。ネイティブでは紙面を組む前に
    /// `theme::compose` で流し込む(画面は常に「本文×テンプレート」)。
    /// 互換の文書では使わない。**配色の `theme` とは別物** — あちらは
    /// 画面の明暗で、こちらは文書の見た目の元
    tmpl: typeset::theme::Theme,
    /// **いまのテンプレートを読んだ場所。** None は同梱の既定。
    ///
    /// 書式を直したときに、配られたテンプレートを書き替えたのか、この文書
    /// だけの写しを作ったのかを言い分けるために持ちます(発注者 2026-08-18
    /// 「テンプレートは指示する人が作る」)
    tmpl_path: Option<PathBuf>,
    /// 置換のパネル。開いている間、打鍵は検索欄に入る
    find_open: bool,
    /// The keyboard is in the search box (the panel can stay open while the body or the
    /// ribbon is used, as in Euro-Office)
    find_focus: bool,
    /// 0=検索語 1=置換後
    find_field: usize,
    find_ed: Editor,
    repl_ed: Editor,
    /// ヘッダー・フッターの編集のパネル。Some(false)=ヘッダー / Some(true)=フッター。
    /// 開いている間、打鍵はここに入る(検索のパネルと同じ方式)
    hf_edit: Option<bool>,
    /// The text that is edited is the note with this index, not a header or footer ([`notetext`])
    note_slot: Option<usize>,
    hf_ed: Editor,
    /// The page whose header or footer holds the caret while one is edited. The text is
    /// edited where it stands on that page, as Euro-Office does, so there is no panel
    hf_page: usize,
    /// The part that `hf_ed` edits: the key of the section in `Document::sect_hf` (none: the
    /// document's own) and which part of it
    hf_slot: (Option<usize>, typeset::HfPart),
    /// The cell of a table of that part whose text `hf_ed` edits (the table among those of the
    /// part, the row, the column); none for the text outside its tables
    hf_cell: HfCell,
    /// For each page the boxes of the cells of the tables of its header and of its footer
    hf_cell_boxes: [Vec<Vec<typeset::CellBox>>; 2],
    /// コメントのパネル(開いている間、打鍵はここに入る)と、付け先の段落番号
    /// **名乗りを打っている最中か**(詳細設定の「コメントの名乗り」)。
    /// 器は `settings.toml` の `user_name` で、表と同じ
    cmt_name_edit: bool,
    cmt_name_ed: Editor,
    cmt_edit: bool,
    cmt_ed: Editor,
    cmt_para: usize,
    /// The part of the paragraph a new comment is on (the selection when it was asked for)
    cmt_range: Option<(usize, usize)>,
    /// The comments of that paragraph as they were when the card opened (Cancel puts them back)
    cmt_orig: Vec<typeset::Comment>,
    /// Which of them is edited; their number for a new comment
    cmt_at: usize,
    /// The text the paragraph is in: the body or a cell
    cmt_target: Target,
    /// The document before the card opened, for Undo
    cmt_was: Option<Box<Snapshot>>,
    /// The time the comment card was opened (a local wall clock); the card shows it under the
    /// name while a new comment has no date yet
    cmt_opened: String,
    /// 透かしのパネル
    wm_edit: bool,
    /// A step of undo was taken for the watermark that is being edited
    wm_stepped: bool,
    /// The header or footer panel took its step of undo (the first typed edit of a session)
    hf_stepped: bool,
    /// Where the typing in the header or the footer left the caret
    hf_typed_to: usize,
    wm_ed: Editor,
    /// しおりのパネル(名前の入力欄つきの一覧)
    bm_open: bool,
    bm_ed: Editor,
    /// **スタイルの新設**(2026-08-16。ネイティブ文書だけ)。
    /// 見た目を直に変える操作を遮り、「この見た目に名前を付ける」へ
    /// 誘導する。中身は(掛けたい見た目, 名前の欄)。
    /// Word の失敗を設計で防ぐ要 — 直接書式より**楽な道が名前を付ける道**
    style_new: Option<typeset::theme::StyleDef>,
    style_ed: Editor,
    /// バージョン履歴のパネル(上書き保存のたびに残る控えの一覧)
    hist_open: bool,
    /// プラグインのパネル(置き場の .py 一覧)
    /// The macros dialog (View > Macros), shared with calc (`ui::macrodlg`)
    macro_dlg: Option<ui::macrodlg::MacroDialog>,
    /// While a macro runs (or between the socket's `macro_begin` and
    /// `macro_end`): all its edits are one step of Ctrl+Z. The time is when it
    /// began, so that a macro that died without `macro_end` does not hold it
    /// for ever
    macro_batch: Option<std::time::Instant>,
    /// The macro recorder (View > Record macro); None while not recording
    rec: Option<crate::rec::Recording>,
    /// リボンの絵ボタンに乗ったときの説明(下のステータスバーに出す)
    hover_hint: Option<&'static str>,
    /// A notice about the file (a missing font) shown as a card at the lower right of the page
    /// area, as Euro-Office's notices, until OK is pressed
    file_notice: Option<SharedString>,
    /// 編集領域の幅(px。ページ幅に合わせるの計算に使う)
    view_w_px: f32,
    /// 左パネル(ナビゲーション)。0=見出し 1=コメント 2=検索
    nav_open: bool,
    nav_tab: u8,
    /// Navigation panel: font size (0 small, 1 medium, 2 large), wrapping of long headings, the
    /// open settings menu, and the headings (by byte position) whose sub-headings are folded
    nav_font: u8,
    nav_wrap: bool,
    nav_menu: bool,
    find_scope_menu: bool,
    /// The left strip with its panel is hidden (the View tab's Left panel box is off)
    left_off: bool,
    nav_folded: Vec<usize>,
    /// 右パネルのいまの面(0=いる場所の設定 1=ページ)。柱のアイコンで切り替える
    rp_tab: u8,
    /// 右パネル(いる場所の設定を直す盤)
    rp_open: bool,
    /// The card of the right panel is collapsed and only the strip of icons shows (Euro-Office
    /// collapses the panel when the icon of the shown panel is pressed again)
    rp_folded: bool,
    /// The panel kind the person chose with the strip of icons (it holds while it applies), the
    /// kind the selection asked for the last time it was drawn, the number field open for typing,
    /// its text, and the drop-down or palette that is open
    rp_user_kind: Option<rpanel::RpKind>,
    rp_auto_last: rpanel::RpKind,
    rp_field: Option<&'static str>,
    rp_ed: Editor,
    rp_combo: Option<&'static str>,
    /// The zoom list of the status bar is open
    zoom_menu_open: bool,
    /// The page the print preview shows (0 based)
    print_page: usize,
    /// File > Print: the range chosen (0 all pages, 1 the page shown, 2 the pages typed), the typed
    /// pages, and the list that is open
    print_range: u8,
    print_pages: String,
    print_open: Option<&'static str>,
    /// The printers of the operating system, the one chosen (`None` is "Save as PDF") and the
    /// copies typed
    print_printers: paper::spool::Printers,
    print_printer: Option<String>,
    print_copies: String,
    /// The margins (top, left, bottom, right in mm) the last "Custom margins" dialog applied
    last_margins: Option<[f32; 4]>,
    /// The pages (0 based) the PDF writer keeps while a print is being written; `None` is all
    pdf_pages: Option<Vec<usize>>,
    /// The two options of the search panel: case sensitive, whole words only
    find_case: bool,
    find_whole: bool,
    /// The dialog that is open (advanced settings, hyperlink)
    dlg: Option<dialogs::Dlg>,
    /// Where the dialog's top left corner is once its title bar has moved it (window px), and
    /// the grab while the title bar is held: pointer and corner at the press, window size
    dlg_pos: Option<(f32, f32)>,
    dlg_grab: Option<(f32, f32, f32, f32, f32, f32)>,
    /// 表示の入切(本家の表示タブ)。リボンのボタン・ステータスバー・右のパネル
    show_toolbar: bool,
    /// "Always show toolbar" is off and a click on a tab shows the ribbon for the moment (it goes
    /// again after a command, a click in the document or Esc)
    tb_peek: bool,
    show_statusbar: bool,
    /// ファイルのページ(タブ0)から戻る先のタブ
    prev_tab: usize,
    /// ファイルのページの右側(0=詳細情報 1=最近開いた)
    file_view: u8,
    /// 文書の情報で編集中の欄(0=作成者 1=タイトル 2=タグ 3=件名 4=コメント)
    file_field: Option<u8>,
    prop_ed: Editor,
    /// HTML の記入(form)。開いた HTML の欄と、送り先の起点
    html_forms: Vec<typeset::html::Form>,
    html_links: Vec<(String, String)>,
    html_origin: Option<String>,
    /// 相対リンクを解く土台(開いた URL そのもの)
    html_base: Option<String>,
    lk_open: bool,
    fm_open: bool,
    fm_field: Option<usize>,
    fm_ed: Editor,
    /// URL を開くパネル
    url_open: bool,
    url_ed: Editor,
    /// いまの配色(レイアウト > 配色の変更)
    theme: usize,
    /// **端末のパネル**(表示 > ターミナル。2026-09-08)。開いた時に起こし、
    /// 閉じても殺さない(もう一度開くと続きから)
    pub(crate) terminal: Option<gpui::Entity<term::TermView>>,
    pub(crate) terminal_open: bool,
    /// 開いた直後の1回だけ、端末に焦点を移す
    pub(crate) terminal_focus: bool,
    /// **Python を選んでいる最中の候補**(2026-09-04 発注者「デフォルトは、
    /// プロジェクトディレクトリーの .venv にして」)。開くときに1度だけ探します
    pub(crate) py_picking: Option<Vec<std::path::PathBuf>>,
    /// Set in the editor that draws the settings of the home page (it is in no tab): the rows
    /// of the workbooks, which the app hands in. The rows of a document are left out
    pub(crate) app_page: Option<Vec<ui::filemenu::OptRow>>,
    /// The name box of the settings is being typed for the time zone (home page only)
    pub(crate) zone_edit: bool,
    /// The ids of the rows of `app_page` that were pressed, for the app to run
    app_pressed: Vec<String>,
    /// A setting was changed on the home page: the open tabs read the settings again
    app_changed: bool,
    /// The recovery copy this document was opened from. It is removed when the document is saved
    pub(crate) recovered_from: Option<PathBuf>,
    /// The recovery copy written last for what is open now
    recover_written: Option<PathBuf>,
    /// 複数ページ(見開き。画面だけの見え方 — 紙は1ページずつのまま)
    multipage: bool,
    /// 印刷モードの、頁ごとの上端(折った後の mm)。紙の絵をここへ置く
    page_tops: Vec<f32>,
    /// The gap between the stacked pages that the fold used, in mm (it follows the zoom: 20 screen px)
    fold_gap_mm: f32,
    /// The zoom the scroll position was last kept for (see `keep_centre_on_zoom`)
    zoom_seen: f32,
    /// The zoom before the last change
    zoom_old: f32,
    /// The left edge of each page when two pages stand side by side (the spread); empty otherwise
    page_lefts: Vec<f32>,
    /// The background colour and border of each paragraph after the template is applied
    /// (byte range of the body, background colour, border). The bands on screen are drawn
    /// from this. They used to be taken from `self.doc` before the template was applied, so
    /// backgrounds set by the template (the note band, the code block) did not show
    /// (2026-09-03). `lay` rebuilds this on every layout
    para_deco: Vec<(std::ops::Range<usize>, Option<String>, bool)>,
    /// 頁ごとの紙。**紙(PDF)と同じ物を使う** — 画面と印刷で食い違わない
    page_papers: Vec<paper::Paper>,
    /// **合成の写しから取ったページの飾り**(ヘッダー, フッター)。
    /// テンプレートが持つ物と、文書が持つ物(docx 由来)の合成の結果。
    /// `doc` は意味だけのままなので、飾りはここを見る(2026-08-18)
    dress_hf: (typeset::HeadFoot, typeset::HeadFoot),
    /// **The styles a header or footer is laid out against.**
    ///
    /// A header's paragraphs name the document's styles, and the style
    /// decides the size, the face and `w:caps` (ECMA-376 17.7.2). The paper
    /// side passes the composed document for this; the screen passed
    /// nothing, so the header of Word's business plan template 8989d4b5
    /// came out in lower case where Word prints capitals (2026-09-21).
    /// Only what the layout reads is kept, not the whole copy: the styles,
    /// and the parts themselves with the sections that name them
    hf_source: typeset::Document,
    /// 同じく(透かし, ページの色)
    dress_page: (Option<String>, Option<String>),
    /// 記入欄の選択肢を聞くパネル(コンボ・ドロップダウンを挿すとき)
    sd_open: bool,
    sd_ed: Editor,
    sd_kind: typeset::SdtKind,
    /// パネルが「選択肢」でなく「記入欄の名前」を聞いている
    sd_naming: bool,
    /// 終了確認のパネル(未保存の変更があるときに出る。窓の中の中央)
    quit_ask: bool,
    /// A save waiting for the answer about a format of the same name in the folder
    fmt_ask: Option<formatask::FormatAsk>,
    /// Set when the document was read from a text file in Shift_JIS
    pub(crate) sjis: Option<textcode::Sjis>,
    /// The warning window that asks a question (the text, and what Yes does)
    msg_box: Option<String>,
    msg_yes: Option<MsgYes>,
    /// The folder whose "macros are stopped" notice was closed in this window,
    /// with the count of refused macros at that time (`pyrun::refusals`); a
    /// different folder or a new refusal shows the notice again
    folder_notice_closed: Option<(std::path::PathBuf, u64)>,
    /// ルビのパネル(選んだ字に読みを振る)
    rb_open: bool,
    rb_ed: Editor,
    /// 表の大きさを打つ欄(2026-08-25 発注者「行×列を選ぶ画面は、数値入力に
    /// しないと選択ではだめでしょう」)。一覧から選ばせる形をやめました
    /// **人が選んだフォルダ。** ファイルの置き場より強く見ます —
    /// 開いたまま別の綴りへ移れないと、綴りを開く意味がありません
    /// (2026-08-26)
    chosen_folder: Option<std::path::PathBuf>,
    tbl_open: bool,
    tbl_ed: Editor,
    /// 一覧でしている仕事。`None` なら何もしていません
    fl_job: Option<FlJob>,
    /// 名前を打つ欄
    fl_ed: Editor,
    /// フォルダーパネルの木(展開と選択)。根は folder() と同期する
    fl_tree: ui::tree::Tree,
    /// パネルに焦点があるか。行を押すと移り、本文を押すか Esc で戻る
    /// (2026-08-31 発注者決め)。真の間は ↑↓←→ と Enter が木に効く
    fl_focus: bool,
    rb_range: std::ops::Range<usize>,
    /// 数式のパネル(LaTeX を打つ)。**組むのはエンジン(typst + mitex)**
    /// (2026-09-02。前は Python の TeX か matplotlib でした)。
    /// 打った原文は絵と一緒に持ち越すので、開き直しても直せる
    eq_open: bool,
    eq_ed: Editor,
    /// 暗号化のパスワード。Some なら保存で ECMA-376 Standard に包む
    encrypt_pw: Option<String>,
    /// パスワードのパネル。pw_pending が Some なら「開くために聞いている」
    pw_open: bool,
    /// The password panel asks for the password that takes the protection off (17.15.1.29)
    pw_unprotect: bool,
    pw_ed: Editor,
    pw_pending: Option<PathBuf>,
    /// A copy of a recovery that waits for its password (path, shown name)
    pw_recover: Option<(PathBuf, String)>,
    /// マクロで置き換える直前の文書(Ctrl+Z で1手で戻すため)
    /// **取り消しの控え。** 文書ごと控える(平文だけでは書式が戻らない)。
    ///
    /// 前は「平文の取り消し(`Editor`)」と「マクロ用に文書を1枚だけ控える」の
    /// 二本立てだった。**書式を変える操作はどちらにも乗っていなかった** —
    /// 太字も揃えも Ctrl+Z で戻らなかった(2026-08-13 に測って分かった)。
    /// 一本にまとめ、打鍵も書式もここへ積む
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    /// 直前の一手が打鍵だったか。**続けて打った分は1手にまとめる** —
    /// 1文字ごとに文書を控えると重いし、戻し方も細かすぎて使いにくい
    typing_run: bool,
    /// Where the caret and the target were after the last typing of the run
    typing_at: Option<(usize, Target, Option<(bool, paper::BoxKind, usize)>)>,
    /// The look the next typed text gets ([`fmtscope`])
    pending_fmt: Option<fmtscope::PendingFmt>,
    /// いま走っている命令が、もう控えを取ったか。
    /// **一手で2枚控えると、Ctrl+Z を2回押さないと戻らない** —
    /// 「空白ページ」は自分で控えたあと、中で打鍵と段落の変更を呼ぶので
    /// 3枚積まれていた(2026-08-13)
    acted: bool,
    /// チャット(文書の隣の申し送り帳)のパネルと入力欄
    chat_open: bool,
    chat_ed: Editor,
    /// 相互参照のパネル(しおり一覧から「文字」「ページ」を挿す)
    xr_open: bool,
    /// 描画の道具(0=ペン 1=蛍光ペン 2=消しゴム)。Some の間はマウスが筆
    tool: Option<u8>,
    /// 書きかけの筆
    ink_cur: Option<typeset::Stroke>,
    /// 筆の取り消しの控え(1操作 = 1枚)
    ink_undo: Vec<Vec<typeset::Stroke>>,
    /// How many images the ink strokes became in the last adoc save (to say in the
    /// status bar)
    ink_svg_count: usize,
    /// 様式(セル)で対応が付かなかった物。組むたびに入れ替わる
    form_notes: Vec<String>,
    /// ページの繰り上げ量(紙と同じ折り方)。筆のページ⇔巻物の変換に使う
    page_offsets: Vec<f32>,
    /// 図形の絵の控え(SVG の鍵 → 画。calc と同じ作り)
    shape_cache: std::cell::RefCell<
        std::collections::HashMap<usize, std::sync::Arc<gpui::Image>>,
    >,
    /// いま選んでいる図形(`doc.shapes` の番号)。複数選んでいるときは主
    /// (最後に押した図形)です
    shape_sel: Option<usize>,
    /// The shape (number in `doc.shapes`) whose text is being typed, and the text as it is typed
    shape_text: Option<usize>,
    /// `shape_text` is the number of a drawing of the file (a text box of a docx), not of a shape
    /// of the editor
    box_text: bool,
    /// Which drawings that number counts: those that stand on a paragraph (`Document::drawings`)
    /// or those in the line (`Document::inline_drawings`)
    box_kind: paper::BoxKind,
    /// The number of the document in this run of the program (`set_doc` gives a new one). Text
    /// copied in another document is told from text of this one by it
    doc_no: u64,
    shape_ed: Editor,
    /// Insert > Shape waits for the page: the shape (preset, title) a press and drag will draw
    shape_draw: Option<(String, String)>,
    /// The drag that draws it: page, start and end in mm on that page, and the top of the page in
    /// the rolled out view
    shape_draw_rect: Option<(usize, f32, f32, f32, f32, f32)>,
    /// Ctrl+クリックで選んだ図形の番号(選んだ順)。1つだけのときも入ります。
    /// 2つ以上あるとき、配置・グループ化・結合の相手はこの図形です
    shape_pick: Vec<usize>,
    /// 図形の一覧で選んだ分類の鍵(2段目の一覧が中身を引くのに使う)
    list_cat: &'static str,
    /// 図形を結合するときの掛け方(0=結合 1=交差 2=減算)。押すたびに回ります
    merge_op: u8,
    /// 図形をつまんでいる間(番号, つかんだ画面の位置mm, つかんだ図形の位置mm)
    shape_drag: Option<(usize, (f32, f32), (f32, f32))>,
    /// The drawing that stands on a paragraph (a picture, a text box or a shape of a docx or an
    /// odt) that is selected, or a picture or drawing that stands in the line: what kind of box
    /// it is, and its number in `Document::drawings` or `Document::inline_drawings`
    draw_sel: Option<(paper::BoxKind, usize)>,
    /// A line of a table that is dragged, or a selection of cells made from the side of a table
    /// (`tablemouse.rs`), and what of a table is under the pointer
    table_drag: Option<tablemouse::TableDrag>,
    table_hover: Option<tablemouse::Spot>,
    /// A drawing held by the mouse (see `drawing_pick.rs`)
    draw_drag: Option<drawing_pick::DrawDrag>,
    /// The shapes of an odt group that are selected as one (their numbers in
    /// `Document::drawings`), while the group is picked; empty when one drawing is. A press on
    /// one of the shapes picks the group, and a second press picks that shape alone
    draw_grp: Vec<usize>,
    /// A press on a picked group of page shapes that has not moved yet: letting go picks that shape alone
    shape_group_click: Option<usize>,
    /// Where each drawing that stands on a paragraph is drawn, from the last layout
    drawing_boxes: Vec<paper::DrawingBox>,
    /// 各ページに**載る最初の行の y**(巻物の座標。1枚目は -∞)。
    ///
    /// **どの枚に属するかはこちらで決める。** `page_offsets` は「紙の上端」で、
    /// 最初の行より余白ぶん上にある — 巻物は空きを詰めて流れるので、その
    /// 上端は前の枚の終わりより手前に来ることがある。境として使うと前の枚の
    /// 末尾が次の枚に化ける(2026-08-17、発表の組み方で踏んだ)
    page_starts: Vec<f32>,
    /// ページごとに載る脚注(`self.page.notes` の添字)。**紙と同じ割り当て** —
    /// PDF と画面で脚注の出るページが食い違わないよう、同じ `paginate_full`
    /// から受け取る
    page_notes: Vec<Vec<usize>>,
    /// 変更履歴を記録中か。記録開始時点の段落の写しを持つ
    track: bool,
    track_base: Option<track::TrackBase>,
    /// The display mode of the review tab, the real document while a mode that
    /// only shows it is on, and the change last picked by Previous / Next with
    /// the selection it left (see `review.rs`)
    review_mode: review::ReviewMode,
    review_stash: Option<Box<review::ReviewStash>>,
    review_cur: Option<(usize, typeset::Place)>,
    /// 自分が置いた排他ロック(.~lock.名前#)。閉じるときに外す
    my_lock: Option<PathBuf>,
    /// The template (.dotx) an untitled document was made from: its parts (styles, theme,
    /// headers, pictures) are carried over into the first save, which asks for a name
    template_src: Option<PathBuf>,
    /// 先客の名乗り(user@host)。居る間は上書き保存をしない
    locked_by: Option<String>,
    /// **紙面に出すヘッダー・フッターの行を、頁ごとに。**
    ///
    /// 頁によってどの部品を使うかが変わります(`w:titlePg` の先頭頁、節ごとの
    /// `w:headerReference`)。前は文書に 1 組だけを組んで、1 頁目の頭と最終頁の
    /// 足に 1 回ずつ描いていたので、2 頁目から先は頭も足も出ず、1 頁目には
    /// 先頭頁用ではなく既定の部品が出ていました(2026-09-21 発注者)。
    /// 紙と同じ [`paper::doc_hf_pairs`] から受け取ります
    header_lines: Vec<Vec<typeset::Line>>,
    footer_lines: Vec<Vec<typeset::Line>>,
    /// What each page's header and footer are (section number, first page), for their labels
    hf_kinds: Vec<paper::HfKind>,
    /// 校正の指摘(レビュー > 校正)。English by the dictionary, Japanese by the notation rules
    proof: Vec<ui::check::Finding>,
    proof_msg: SharedString,
    /// 辞書は起動時に1回だけ読む
    checker: ui::check::Checker,
}

/// What is selected, as far as the ribbon rules go
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SelKind {
    /// Text, or only the caret
    Text,
    /// A picture
    Picture,
    /// A shape that stands on the page
    Shape,
}

/// Whether the ribbon control `id` can be used for the selection, as Euro-Office locks it
/// (`Toolbar.js` onApiFocusObject, `PageLayout.js` onApiFocusObject). While a picture is
/// selected no paragraph is selected, so line spacing, borders, the indent and spacing boxes
/// of the Layout tab, the comment button and the insertions that need a paragraph are
/// dimmed; shading stays. The ordering, align, group and merge buttons need a shape: the
/// document orders only shapes (a picture on a line is inline, which Euro-Office dims too).
pub(crate) fn selection_allows(id: &str, sel: SelKind) -> bool {
    match id {
        "img-movefrwd" | "img-movebkwd" | "img-align" | "img-group" | "shapes-merge" => sel == SelKind::Shape,
        "linespace" | "borders" | "dropcap" | "instable" | "pagebreak" | "blankpage" | "datetime"
        | "fn-datetime" | "insequation" | "inssymbol" | "columns" | "co-addcomment" | "lay-spin" => {
            sel != SelKind::Picture
        }
        _ => true,
    }
}

impl Writer {
    /// What is selected now
    pub(crate) fn selection_kind(&self) -> SelKind {
        if self.shape_sel.is_some() {
            SelKind::Shape
        } else if self.draw_sel.is_some_and(|(k, i)| self.drawing_is_picture(k, i)) {
            SelKind::Picture
        } else {
            SelKind::Text
        }
    }

    /// **いま押せるか**(2026-08-21 の B-5「灰色をボタン単位に」)。
    /// 考え方は表の同じ関数の註のとおりです。
    pub(crate) fn can_press(&self, id: &str) -> bool {
        match id {
            // 目次・図表目次の「更新」は、**もう入れてあるときだけ**。
            // 入れていない文書で押しても、更新する物がありません
            "toc-update" => self
                .doc
                .paragraphs()
                .any(|p| matches!(p.style, typeset::ParaStyle::Toc(_))),
            "tof-update" => self
                .doc
                .paragraphs()
                .any(|p| p.style == typeset::ParaStyle::Tof),
            // The wrapping button: a picture, shape or text box of the text is selected
            "img-wrapping" => self.wrap_available(),
            // Controls that Euro-Office locks by what is selected (see `selection_allows`)
            "img-movefrwd" | "img-movebkwd" | "img-align" | "img-group" | "shapes-merge" | "linespace"
            | "borders" | "dropcap" | "instable" | "pagebreak" | "blankpage" | "datetime" | "fn-datetime"
            | "insequation" | "inssymbol" | "columns" | "co-addcomment" => selection_allows(id, self.selection_kind()),
            // Cut and Copy need something selected (text, a picture or shape, a cross-text selection)
            "cut" | "copy" => {
                !self.editor_ref().selection().is_empty() || self.extent.is_some() || self.shape_sel.is_some() || self.draw_sel.is_some()
            }
            // Undo and Redo need a step to go back to (the panel being typed in has its own)
            "undo" => !self.undo_stack.is_empty() || self.in_panel_not_hf() || self.macro_dlg.is_some(),
            "redo" => !self.redo_stack.is_empty() || self.in_panel_not_hf() || self.macro_dlg.is_some(),
            // コメントの削除は、いまの段落にコメントが付いているときだけ
            "co-delcomment" => self
                .doc
                .paragraphs()
                .nth(self.cursor_para().0)
                .is_some_and(|p| !p.comments.is_empty()),
            _ => true,
        }
    }

    /// **控えを取る頃合いか**(2026-08-21)。統合アプリが全部のタブを
    /// 見て回るので、判定はここに出します。
    ///
    /// *前は見張りが `run()` の中にありました* — 単体を起こしたときしか
    /// 動かず、**配っている aiseed-office では控えが1つも取れていません
    /// でした**(実機で確かめた)。
    pub fn recover_due(&self) -> bool {
        self.recover_secs > 0
            && self.dirty
            && self.recover_at.elapsed().as_secs() >= self.recover_secs
    }

    /// 見に行く間隔(控えの間隔より細かく。ただし毎秒は回さない)
    pub fn recover_poll(&self) -> u64 {
        self.recover_secs.clamp(5, 30)
    }

    /// 控えを取る(原本は上書きしません)
    pub fn take_recover(&mut self, cx: &mut Context<Self>) {
        self.write_recover(cx);
    }

    /// **書きかけがあるか**(`officework` が持ち替えの前に聞きます)。
    ///
    /// *開いている全部のタブを見ます。* 持ち替えは画面ごと作り直すので、
    /// 裏のタブの書きかけも一緒に消えます — いま見ている物だけを見ると、
    /// 「保存したのに消えた」が起きます
    pub fn has_unsaved(&self) -> bool {
        self.dirty || (0..self.files.len()).any(|i| self.file_dirty(i))
    }

    /// Show a message in the status bar (to say why switching was refused).
    pub fn say(&mut self, msg: impl Into<gpui::SharedString>) {
        self.status = msg.into();
    }

    /// **`officework` の中に埋め込まれたと伝える**(統合の段1)。
    ///
    /// これを立てると、一覧のクリックは自分で開かず `open_request` に置きます。
    pub fn set_embedded(&mut self) {
        self.embedded = true;
    }

    /// Makes this editor the one that draws the settings of the home page: only its page of the
    /// advanced settings is shown, with the settings of the app and `rows` (the settings of the
    /// workbooks). It holds no document.
    pub fn set_app_page(&mut self, rows: Vec<ui::filemenu::OptRow>) {
        if self.app_page.is_none() {
            self.status = "".into();
        }
        self.app_page = Some(rows);
        self.tab = 0;
        self.file_view = 2;
    }

    /// The labels of the rows of the settings page.
    pub fn option_labels(&self) -> Vec<String> {
        self.option_rows().into_iter().map(|r| r.label).collect()
    }

    /// What was pressed on the page of [`Self::set_app_page`]: the ids of the rows handed in, and
    /// whether a setting was changed since the last call.
    pub fn take_app_page(&mut self) -> (Vec<String>, bool) {
        (std::mem::take(&mut self.app_pressed), std::mem::take(&mut self.app_changed))
    }

    /// The appearance of the page drawn for the home page (which follows the shown tab).
    pub fn set_look(&mut self, dark: bool, scale: f32) {
        self.dark = dark;
        self.ui_scale = scale;
    }

    /// The recovery copies that belong to this document as it is open now: the one it was
    /// recovered from and, when it has unsaved changes, the one written while it is edited. A copy
    /// of a file that is open without changes is left over from an earlier run.
    pub fn own_recover_copies(&self) -> Vec<PathBuf> {
        let path = self.path.as_deref();
        let running = ops::DOC_COPY_EXTS.iter().filter(|_| self.dirty && path.is_some()).map(|e| crate::io::backup_path(path, e));
        let untitled = self.dirty.then(|| crate::io::backup_path(path, self.recover_ext()));
        self.recovered_from.iter().chain(&self.recover_written).cloned().chain(running).chain(untitled).collect()
    }

    /// Reads the settings of the app again (they were changed on the home page).
    pub fn reload_settings(&mut self) {
        self.dark = ui::dark_at_start();
        self.ui_scale = ui::ui_scale();
        self.autocorrect = crate::doc::autocorrect_setting();
        self.ruler_unit = crate::doc::ruler_unit_setting();
        if !cfg!(test) {
            self.image_from = ui::image_from();
        }
        self.checker.set_off_from_setting(ui::settings::get(ui::check::Checker::SETTING).as_deref());
        self.lay();
    }

    /// **いまファイルのページを出しているか**(統合の段8)。
    ///
    /// 埋め込みのときは、このページを描くのは aiseed-office です。
    /// 左の列は aiseed-office が持ち、右側だけ [`Self::file_pane`] で返します
    pub fn on_file_page(&self) -> bool {
        self.tab == 0
    }

    /// **ボタンの場所の控え**(点検の道具が座標を当てずに押せるように)。
    ///
    /// aiseed-office がファイルのページを描くとき、左の列の位置を控えるのは
    /// この箱です。渡さないと、実機の点検が座標を当てるしかなくなります
    /// (2026-09-04。統合の段8)
    pub fn btn_boxes(&self) -> ui::filemenu::Boxes {
        self.btn_box.clone()
    }

    /// **いま選んでいるリボンの段**(`officework` が画面をまたいで持ち越す)。
    /// **入切のボタンが、いま入っているか**(2026-08-21 発注者
    /// 「押せるボタンだけでなくトグルボタンを作って」)。表の画面と同じ形です。
    pub(crate) fn is_on(&self, id: &str) -> bool {
        match id {
            "show-toolbar" => self.show_toolbar,
            "show-statusbar" => self.show_statusbar,
            "nav" | "show-left" => self.nav_open,
            "show-right" => self.rp_open,
            "darkmode" => self.dark,
            _ => false,
        }
    }

    pub fn ribbon_tab(&self) -> usize {
        self.tab
    }

    /// **このボタンをいま押せるか**(リボンは1つ。2026-09-04)。
    /// 実装済み(ready)で、この画面が知っていて(HANDLED)、的がいまあること。
    /// 文章の画面の的の順は [字(段落), 表の中ならセル, 節, 文書]
    pub(crate) fn usable_here(&self, cmd: &ribbon::Cmd) -> bool {
        if !cmd.ready || !Self::HANDLED.contains(&cmd.id) {
            return false;
        }
        // The text of an .adoc takes only what works on text (src/code.rs)
        if self.code.is_some() && !code::CODE_OK.contains(&cmd.id) {
            return false;
        }
        // A docx shown only takes what looks at it
        if self.view_only && !Self::VIEW_OK.contains(&cmd.id) {
            return false;
        }
        // A document protected against editing takes what the protection lets through
        if self.protection_refuses(cmd.id) {
            return false;
        }
        // A Markdown document takes what Markdown can write (src/mdpanel.rs)
        if self.md_refuses(cmd.id) {
            return false;
        }
        // The view switch is for an .adoc
        if cmd.id == "code-view" && !self.can_switch_code_view() {
            return false;
        }
        // Pause is for a recording that is going on
        if cmd.id == "macros-pause" && self.rec.is_none() {
            return false;
        }
        match ribbon::target_of(cmd.id) {
            ribbon::Target::Cell => self.cursor_table().is_some(),
            ribbon::Target::Sheet => false,
            _ => true,
        }
    }

    /// 文脈タブ(ピボット・表のデザイン)を隠すか。文章の画面には出す条件が
    /// まだ無い(表の中の表のデザインは、的の順を付ける回で)
    pub(crate) fn ctx_tab_hidden(i: usize) -> bool {
        ribbon::skeleton()
            .get(i)
            .is_some_and(|tb| tb.cmds.iter().any(|c| c.id == "pivot-layout" || c.id == "td-header"))
    }

    /// **いま押せるボタンが1つも無い段は隠す**(文脈タブと同じ扱い。2026-09-04)。
    /// リボンは1つだが、全部が灰色の段を並べても押す物が無い。表の中で
    /// セルの操作が効くようになれば、その段は自然に現れる
    pub(crate) fn tab_hidden_now(&self, i: usize) -> bool {
        if Self::ctx_tab_hidden(i) {
            return true;
        }
        // A Markdown document keeps the tabs of the ribbon; the buttons it cannot write are grey
        if self.is_marked_doc() {
            return false;
        }
        // A tab that holds only the user's Python buttons (a tab made by the
        // ribbon settings file) stays shown
        ribbon::tabs().get(i).is_some_and(|tb| !tb.cmds.iter().any(|c| self.usable_here(c)))
            && ribbon::user_cmds_for(ribbon::App::Writer, i).is_empty()
    }

    /// リボンの段を選ぶ。**この画面に無い段は動かしません**。
    pub fn set_ribbon_tab(&mut self, i: usize) {
        if i < ribbon::writer_tabs().len() {
            self.tab = i;
            self.part_leave_file_tab();
        }
    }

    /// 画面が暗い側か(`officework` がタブの行の色を合わせるのに使う)。
    pub fn is_dark(&self) -> bool {
        self.dark
    }

    /// **いま開いているファイルの道**(`officework` がタブを引き当てるのに使う)。
    /// まだ名前が無ければ `None` です。
    pub fn opened_path(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }

    /// Whether the document has no file yet and is a Markdown one (Save proposes `.md`)
    pub fn is_new_markdown(&self) -> bool {
        self.is_new_md()
    }

    /// The file whose name the title and the tab show: the saved path, else the old-format
    /// file or the template the document was opened from.
    pub fn shown_path(&self) -> Option<&std::path::Path> {
        self.path.as_deref().or(self.shown_src.as_deref())
    }

    /// **この文書を開く**(`officework` が頼む口。統合の段1)。
    ///
    /// いまは writer の中のタブで開きます。段2 でタブの持ち主が aiseed-office に
    /// 移ったら、ここは「いま見ている物を差し替える」だけになります。
    pub fn open_path(&mut self, p: PathBuf) {
        self.open_in_tab(p);
    }

    /// **フォルダを開いた姿にする**(`officework` の起動。DESIGN「A-1」)。
    ///
    /// ファイルは開きません。右のパネルにそのフォルダの中身を出すだけで、
    /// 何を開くかは使う人が選びます — *フォルダを開くとは、そういうこと*です
    /// (エディタと同じ形。DESIGN「アプリはフォルダを開く形にする」)。
    pub fn show_folder(&mut self, dir: std::path::PathBuf) {
        // **選んだことを覚えます。** 覚えないと `folder()` が開いている
        // ファイルの親を返し、一覧が切り替わりません(2026-08-26)
        self.chosen_folder = Some(dir.clone());
        ui::settings::set("folder", &dir.display().to_string());
        // **綴りの .venv を Python の第一候補にします**(2026-08-24)。
        // エディタと同じ作法で、同じフォルダを見ている3つの道具が
        // 同じ Python を使うようにするためです
        pyrun::set_work_dir(Some(dir.clone()));
        self.rp_open = true;
        self.rp_folded = false;
        self.rp_tab = 3; // フォルダの中身
        self.status = ui::tf!("opened_pick_file_list",
                              dir.display().to_string())
            .into();
    }

    /// 打った分を取り消して、文書の字に戻す(保護と、編集できない塊で使う)
    pub(crate) fn undo_typing(&mut self) {
        self.ed.clear_marked();
        let want = match self.target {
            Target::Body => self.doc.body_text(),
            Target::Cell { table, row, col } => self
                .doc
                .tables()
                .nth(table)
                .and_then(|t| t.rows.get(row))
                .and_then(|r| r.get(col))
                .map(cell_text)
                .unwrap_or_default(),
        };
        while self.ed.text() != want {
            if !self.ed.undo() {
                self.ed = Editor::new(&want);
                break;
            }
        }
    }

    /// A new press of a key or of the mouse is a new action: the next change takes a checkpoint
    /// of its own, whichever path handles the press. One action that checkpoints several times
    /// stays one step (the flag is set again by the first), and so does a drag.
    pub(crate) fn new_action(&mut self) {
        self.acted = false;
    }

    /// **打鍵の入口の控え。** 命令(`run_cmd`)の外から文書を変えるときに
    /// 使います。命令の中で使う `acted` の旗は命令の前後でしか倒れないので、
    /// 打鍵の道ではここで倒してから控えます。倒さないと、前の打鍵の控えに
    /// まとめられて、Ctrl+Z の1手になりません
    pub(crate) fn key_checkpoint(&mut self, typing: bool) {
        // The header and the footer take the step of a key where its text goes into the document
        if self.hf_edit.is_some() && self.keys_go_to_hf() {
            return;
        }
        self.acted = false;
        self.checkpoint(typing);
        self.acted = false;
    }

    /// ボタンの側から本文の字を替えたとき(記入欄の切り替えなど)。
    /// `on_edited` の検査(保護・欄の種類)を通さずに、文書へ写して組み直します
    pub(crate) fn edited_by_button(&mut self) {
        self.dirty = true;
        self.relayout();
        self.follow_caret();
    }

    /// 文書の保護の種類(docx の `w:documentProtection` の `w:edit`)。
    /// `None` は保護なし。値は readOnly / comments / trackedChanges / forms
    pub(crate) fn prot_mode(&self) -> Option<&str> {
        if self.view_only || self.part_ro() || self.review_locked() {
            return Some("readOnly");
        }
        self.doc.protection.as_deref()
    }

    /// Whether the caret, or the start of the selection, is in a field of a form
    fn field_near_caret(&self) -> bool {
        if self.target != Target::Body {
            return false;
        }
        let sel = self.ed.selection();
        let t = self.ed.text();
        [sel.start, self.ed.cursor()].into_iter().any(|at| t.is_char_boundary(at) && self.field_at_edit(at).is_some())
    }

    /// いまの打鍵が保護で止まるか。`in_field` は打った所が記入欄の中か。
    /// readOnly と comments は本文を変えられません。forms は記入欄の中だけ
    /// 打てます。trackedChanges は打てます(変更履歴が必ず付きます)
    pub(crate) fn typing_blocked(&self, in_field: bool) -> bool {
        match self.prot_mode() {
            None | Some("trackedChanges") => false,
            Some("forms") => !in_field,
            Some(_) => true,
        }
    }

    /// The message to show in the status bar when protection blocked the edit
    pub(crate) fn protection_message(&self) -> &'static str {
        if self.review_locked() {
            return ui::t!("review_view_locked");
        }
        if self.view_only || self.part_ro() {
            return ui::t!("docx_view_only");
        }
        match self.prot_mode() {
            Some("comments") => ui::t!("blocked_comments_mode"),
            Some("forms") => ui::t!("blocked_forms_mode"),
            _ => ui::t!("protected_read_only_protection"),
        }
    }

    /// 打鍵で本文のどこが変わったか(文書の字と編集中の字の、共通の頭の長さ)。
    /// 打った後に呼びます。位置は打つ前の文書の側の値です
    pub(crate) fn edit_pos(&self) -> usize {
        let old = self.doc.body_text();
        let new = self.ed.text();
        let mut n = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        while n > 0 && !old.is_char_boundary(n) {
            n -= 1;
        }
        n
    }

    /// 打った所(打つ前の文書の位置)にある記入欄。
    /// その位置の直前の字と、その位置の字のどちらかが欄なら、欄の中と見ます
    pub(crate) fn field_at_edit(&self, at: usize) -> Option<typeset::Sdt> {
        let old = self.doc.body_text();
        let at = at.min(old.len());
        let next = old[at..].chars().next().map(|c| at + c.len_utf8());
        let range = self
            .doc
            .sdt_range_at(at)
            .or_else(|| next.and_then(|n| self.doc.sdt_range_at(n)))?;
        self.doc.char_format_at(range).sdt.as_deref().cloned()
    }

    /// カーソルの記入欄(あれば)。`sdt_at` と同じですが、欄の頭でも当たります
    pub(crate) fn field_here(&self) -> Option<typeset::Sdt> {
        if self.target != Target::Body {
            return None;
        }
        self.field_at_edit(self.ed.cursor())
    }

    /// チェックとラジオの欄を切り替える(☐ ⇄ ☑)。切り替えたら真。
    /// カーソルの前後の1字を見て入れ替えます
    pub(crate) fn toggle_check(&mut self) -> bool {
        let Some(sd) = self.field_here() else { return false };
        if !matches!(sd.kind, typeset::SdtKind::Checkbox | typeset::SdtKind::Radio) {
            return false;
        }
        let text = self.ed.text().to_string();
        let cur = self.ed.cursor().min(text.len());
        let raw = self.doc.char_format_at(cur.saturating_sub(1)..cur).sdt_raw.clone();
        let (on_c, off_c) = formfield::check_states(raw.as_ref().map(|r| r.pr.as_str()));
        let is_box = |c: char| c == '☐' || c == '☑' || c == on_c || c == off_c;
        let (s0, e0) = match text[..cur].char_indices().next_back() {
            Some((i, c)) if is_box(c) => (i, cur),
            _ => match text[cur..].chars().next() {
                Some(c) if is_box(c) => (cur, cur + c.len_utf8()),
                _ => return false,
            },
        };
        self.toggle_check_range(s0..e0, sd)
    }

    /// カーソルのある段落が「原文のまま持ち越した塊」か
    pub(crate) fn raw_para_at_cursor(&self) -> bool {
        let (pi, _) = self.cursor_para();
        self.doc.paragraphs().nth(pi).is_some_and(|p| p.raw_adoc.is_some())
    }

}

impl HasEditor for Writer {
    fn editor(&mut self) -> &mut Editor {
        // 置換・ヘッダーのパネルが開いている間、入力(IME含む)はそちらへ入る。
        // 別の入力部品を作らず、同じ Editor と結線を使い回す
        // 書体の一覧が開いている間、打鍵は絞り込みの欄へ流します
        // The macros dialog takes every key while it is open
        if let Some(d) = self.macro_dlg.as_mut() {
            d.editor_mut()
        } else if let Some(f) = self.font_filter.as_mut() {
            f
        } else if let Some(s) = self.sym.as_mut().filter(|s| s.typing()) {
            s.editor_mut()
        } else if self.rp_field.is_some() || self.dlg.is_some() {
            &mut self.rp_ed
        } else if self.pw_open {
            &mut self.pw_ed
        } else if self.file_field.is_some() {
            &mut self.prop_ed
        } else if self.find_open && self.find_focus {
            if self.find_field == 0 { &mut self.find_ed } else { &mut self.repl_ed }
        } else if self.shape_text.is_some() {
            &mut self.shape_ed
        } else if self.hf_edit.is_some() {
            &mut self.hf_ed
        } else if self.cmt_name_edit {
            &mut self.cmt_name_ed
        } else if self.cmt_edit {
            &mut self.cmt_ed
        } else if self.wm_edit {
            &mut self.wm_ed
        } else if self.style_new.is_some() {
            &mut self.style_ed
        } else if self.bm_open {
            &mut self.bm_ed
        } else if self.url_open {
            &mut self.url_ed
        } else if self.fm_field.is_some() {
            &mut self.fm_ed
        } else if self.fl_job.is_some() {
            &mut self.fl_ed
        } else if self.tbl_open {
            &mut self.tbl_ed
        } else if self.rb_open {
            &mut self.rb_ed
        } else if self.eq_open {
            &mut self.eq_ed
        } else if self.sd_open {
            &mut self.sd_ed
        } else if self.chat_open {
            &mut self.chat_ed
        } else {
            &mut self.ed
        }
    }
    fn before_edit(&mut self, typing: bool) {
        if self.macro_dlg.is_some() {
            return; // typing in the dialog does not touch the document's undo
        }
        self.checkpoint(typing);
        // What is typed over the hint of a field is not a hint: the field stops showing it
        if typing && !self.ed.selection().is_empty() {
            let sel = self.ed.selection();
            if self.placeholder_range(sel.start) == Some(sel.clone()) {
                self.consume_placeholder(sel.start);
            }
        }
    }
    /// **数学オートコレクト**(`\alpha` → α)。2026-08-20 発注者
    /// 「双方でできるようにしたいです」。
    ///
    /// 仕掛けは前から `ui::handler` の共通の物で、**calc だけが名乗り出て**
    /// いました。文章のほうが数式の綴りを打つ場面は多いくらいです。
    ///
    /// 掛けない場所は calc と同じ考え方で、**本文と表のセルだけ**に掛けます —
    /// 検索の欄や名前の欄で勝手に替わると、探せない・付けられないになります。
    fn math_autocorrect(&self) -> bool {
        self.autocorrect
            && self.macro_dlg.is_none()
            && !self.find_typing()
            && !self.pw_open
            && !self.bm_open
            && !self.url_open
            && self.file_field.is_none()
            && self.fm_field.is_none()
            // 数式の小窓は **TeX の綴りをそのまま渡す**(置き換えたら式が壊れる)
            && !self.eq_open
    }
    fn on_autocorrect(&mut self, was: &str) {
        self.status =
            ui::tf!("turned_into_symbol_backspace", was).into();
    }
    fn editor_ref(&self) -> &Editor {
        if let Some(d) = self.macro_dlg.as_ref() {
            d.editor_ref()
        } else if let Some(f) = self.font_filter.as_ref() {
            f
        } else if let Some(s) = self.sym.as_ref().filter(|s| s.typing()) {
            s.editor_ref()
        } else if self.rp_field.is_some() || self.dlg.is_some() {
            &self.rp_ed
        } else if self.pw_open {
            &self.pw_ed
        } else if self.file_field.is_some() {
            &self.prop_ed
        } else if self.find_typing() {
            if self.find_field == 0 { &self.find_ed } else { &self.repl_ed }
        } else if self.shape_text.is_some() {
            &self.shape_ed
        } else if self.hf_edit.is_some() {
            &self.hf_ed
        } else if self.cmt_name_edit {
            &self.cmt_name_ed
        } else if self.cmt_edit {
            &self.cmt_ed
        } else if self.wm_edit {
            &self.wm_ed
        } else if self.style_new.is_some() {
            &self.style_ed
        } else if self.bm_open {
            &self.bm_ed
        } else if self.url_open {
            &self.url_ed
        } else if self.fm_field.is_some() {
            &self.fm_ed
        } else if self.fl_job.is_some() {
            &self.fl_ed
        } else if self.tbl_open {
            &self.tbl_ed
        } else if self.rb_open {
            &self.rb_ed
        } else if self.eq_open {
            &self.eq_ed
        } else if self.sd_open {
            &self.sd_ed
        } else if self.chat_open {
            &self.chat_ed
        } else {
            &self.ed
        }
    }
    fn on_edited(&mut self) {
        if self.typing_run {
            self.typing_at = Some(self.typing_place());
        }
        if self.macro_dlg.is_some() {
            return; // keys in the macros dialog never change the document
        }
        if self.sym_typing() {
            // What is typed in the Symbol window never changes the document
            self.symbol_edited();
            return;
        }
        self.extent = None;
        if self.find_typing() && self.find_field == 0 {
            self.find_first();
        }
        if !self.find_typing() {
            self.find_note = None;
        }
        if self.pw_open || self.find_typing() || self.rp_field.is_some() || self.dlg.is_some() {
            // パスワード・検索欄・右パネルの数の欄への打鍵は文書を変えない
            return;
        }
        if self.chat_open || self.file_field.is_some() || self.fl_job.is_some()
            || self.tbl_open || self.rb_open || self.eq_open
            || self.url_open || self.fm_field.is_some() || self.sd_open {
            // チャット・文書の情報・ルビの入力欄。打鍵は(確定まで)文書を変えない
            return;
        }
        if let Some(i) = self.shape_text {
            self.shape_text_edited(i);
            return;
        }
        // AsciiDoc blocks carried over as source are not edited by typing (decided 2026-08-18).
        // Notes and code blocks break when they are changed without knowing their meaning.
        // They are shown, saved and written back as they are, but typing into them is refused
        if self.target == Target::Body && self.hf_edit.is_none() && self.raw_para_at_cursor() {
            self.undo_typing();
            self.status = ui::t!(
                "asciidoc_block_not_handle"
            )
            .into();
            return;
        }
        // **A table read from a file (`table::`) is not edited.** What was typed, deleted or
        // pasted in its cells is taken back, and the reason is said
        if self.in_external_table()
            && self.hf_edit.is_none()
            && !self.wm_edit
            && !self.cmt_edit
            && !self.bm_open
        {
            self.undo_typing();
            self.refuse_external_table();
            return;
        }
        // 本文を打っているときは、どこを打ったかと、そこが記入欄かを見る
        let body_edit = self.target == Target::Body
            && self.hf_edit.is_none()
            && !self.wm_edit
            && !self.cmt_edit
            && !self.bm_open;
        let (edit_at, field) = if body_edit {
            let at = self.edit_pos();
            (at, self.field_at_edit(at))
        } else {
            (0, None)
        };
        // 空白キーでチェックの欄を切り替える(☐ ⇄ ☑)。打った空白は入れない
        if let Some(sd) = &field {
            let typed_space = {
                let new = self.ed.text();
                let old_len = self.doc.body_text().len();
                new.len() == old_len + 1 && new[edit_at..].starts_with(' ')
            };
            if typed_space
                && matches!(sd.kind, typeset::SdtKind::Checkbox | typeset::SdtKind::Radio)
                && !matches!(self.prot_mode(), Some("readOnly") | Some("comments"))
            {
                self.undo_typing();
                self.toggle_check();
                return;
            }
        }
        // コメントだけの保護では、コメントの欄の打鍵は通す
        let comment_ok = self.prot_mode() == Some("comments") && self.cmt_edit;
        if self.typing_blocked(field.is_some()) && !comment_ok {
            // 保護。**打った分を取り消して、文書は変えない。**
            // パネル(ヘッダー等)の打鍵は文書に入る前なので、パネルごと閉じて捨てる
            if self.hf_edit.is_some() || self.wm_edit || self.cmt_edit {
                self.hf_edit = None;
                self.wm_edit = false;
                self.cmt_edit = false;
            }
            if !self.bm_open {
                self.undo_typing();
            }
            self.status = self.protection_message().into();
            return;
        }
        // ドロップダウンは選ぶだけの欄。打ち足しは入れない
        if field.as_ref().is_some_and(|sd| sd.kind == typeset::SdtKind::Dropdown) {
            self.undo_typing();
            // The letter is not taken; the list of the choices opens instead (as in Euro-Office)
            self.form_open_for_typing();
            self.status = ui::t!("dropdown_pick_only").into();
            return;
        }
        if let Some(footer) = self.hf_edit {
            // パネルの打鍵はその場で文書のヘッダー・フッターに反映する
            let text = self.hf_ed.text().to_string();
            // A run of typing is one step of Undo while the caret stays where the typing left it;
            // a key or a command that took its step already does not take another
            let before = self.hf_ed.last_splice().map_or(0, |s| s.end);
            let run = self.hf_stepped && self.hf_typed_to == before;
            if !run && !self.acted {
                self.acted = false;
                self.checkpoint_always();
                self.acted = false;
                // The key has changed the text already: Undo puts the caret where it stood before
                if let Some(h) = self.undo_stack.last_mut().filter(|_| self.hf_ed.last_splice().is_some()).and_then(|s| s.hf.as_mut()) {
                    (h.cursor, h.anchor) = (before, before);
                }
            }
            self.hf_stepped = true;
            self.hf_typed_to = self.hf_ed.cursor();
            let splice = self.hf_ed.last_splice();
            self.hf_edit_paras(footer, splice.map(|s| s.start), |paras| typeset::set_paras_text_at(paras, &text, splice));
            // What is recorded stands in the part at once
            self.record_now();
            self.hf_edit_paras(footer, None, |_| ());
            self.dirty = true;
            self.apply_pending_fmt();
            // (the layout keeps the parts of the sections)
            if self.page_src.is_some() || !self.doc.sect_hf.is_empty() || self.note_slot.is_some() {
                // The page pictures, the PDF and the print are made from the copy the layout
                // keeps, faces of the letters included: without a layout the typed letters
                // showed nowhere
                self.lay();
                self.note_follow();
            } else {
                self.refresh_hf();
            }
            return;
        }
        if self.bm_open {
            // しおりのパネルは名前の入力欄。打鍵は文書を変えない
            return;
        }
        if self.wm_edit {
            // 透かしのパネル。空にすると外れる
            let text = self.wm_ed.text().to_string();
            let new = if text.is_empty() { None } else { Some(text) };
            // One step of undo for the whole editing of the watermark
            if new != self.doc.watermark && !self.wm_stepped {
                self.wm_stepped = true;
                self.acted = false;
                self.checkpoint_always();
                self.acted = false;
            }
            self.doc.watermark = new;
            self.dirty = true;
            // The page pictures carry the watermark: lay out again
            self.lay();
            return;
        }
        if self.cmt_edit {
            // コメントのパネル。空にすると外れる(1つ目のコメントを編集する)
            let text = self.cmt_ed.text().to_string();
            // **名乗りは設定から**(表と同じ器)。設定していなければ空 =
            // 名乗らない。前は `$USER` を黙って入れていて、配った docx に
            // OS の利用者名が乗っていた(2026-08-20)
            let author = ui::author_name();
            let mut cs = self.cmt_orig.clone();
            match cs.get_mut(self.cmt_at) {
                Some(_) if text.is_empty() => {
                    cs.remove(self.cmt_at);
                }
                Some(c) => c.text = text,
                None if text.is_empty() => {}
                None => cs.push(typeset::Comment {
                    author,
                    text,
                    date: Some(book::tz::local_now().1),
                    initials: None,
                    range: self.cmt_range,
                    ..Default::default()
                }),
            }
            self.cmt_set(cs);
            self.dirty = true;
            return;
        }
        self.apply_pending_fmt();
        self.dirty = true;
        if body_edit || matches!(self.target, Target::Cell { .. }) {
            self.flush_target();
            if self.list_as_typed() {
                self.follow_caret();
                return;
            }
        }
        let mut lap = paper::timing::Lap::new("on_edited");
        self.relayout();
        lap.mark("relayout");
        self.follow_caret();
        lap.mark("follow_caret");
    }
}


/// **開いているファイル1つぶんの持ち物**(2026-08-19 発注者「Zed と同じ
/// ように複数ファイルを開くことができるようにして」)。
///
/// いま見ているファイルの分は `Writer` の欄にそのまま入っていて、ここの
/// `file_at` 番目は空の置き場です。切り替えるときに入れ替えます —
/// 文書のタブ(`docs`)と同じ作法で、`self.doc` を見ている所を書き替えずに
/// 済みます。
pub(crate) struct OpenFile {
    doc: Document,
    docs: Vec<Document>,
    doc_at: usize,
    ed: Editor,
    path: Option<PathBuf>,
    seen: Option<ops::Seen>,
    dirty: bool,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    scroll_mm: f32,
    native: bool,
    /// The document was read from an odt (or written as one): its paragraphs and runs hold
    /// what the odt said, so an odt is written from them as they are
    odt_source: bool,
    tmpl: typeset::theme::Theme,
    tmpl_path: Option<PathBuf>,
    notes: Vec<SharedString>,
    /// The split view of an .adoc edited as its text, and the paper its
    /// text is laid out on: without them, going back to the tab would save
    /// the text through the AsciiDoc writer and break it
    code: Option<code::CodeView>,
    pg: typeset::PageSetup,
    view_only: bool,
}

impl Default for OpenFile {
    fn default() -> Self {
        OpenFile {
            doc: Document::default(),
            docs: Vec::new(),
            doc_at: 0,
            ed: Editor::new(""),
            path: None,
            seen: None,
            dirty: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            scroll_mm: 0.0,
            native: false,
            odt_source: false,
            tmpl: typeset::theme::default_theme(),
            tmpl_path: None,
            notes: Vec::new(),
            code: None,
            pg: typeset::PageSetup::default(),
            view_only: false,
        }
    }
}

/// 取り消しの控え1枚。**文書と平文とカーソルを揃えて持つ** —
/// 別々に戻すと、文書と画面の言うことが食い違う。
#[derive(Clone)]
pub(crate) struct Snapshot {
    doc: Document,
    text: String,
    cursor: usize,
    /// The other end of the selection (equal to `cursor` when nothing is selected)
    anchor: usize,
    target: Target,
    /// The recording of changes as it stood: undoing a review command or a deletion puts the
    /// base back with the text, so that the difference is not recorded twice
    track_base: Option<track::TrackBase>,
    /// The header or the footer that was edited
    hf: Option<HfPlace>,
}

/// A cell of a table in a header or footer: the table, the row and the column
pub(crate) type HfCell = Option<(usize, usize, usize)>;

/// Where the caret is in the header or the footer that is edited
#[derive(Clone, Copy)]
struct HfPlace {
    footer: bool,
    note: Option<usize>,
    slot: (Option<usize>, typeset::HfPart),
    cell: HfCell,
    page: usize,
    cursor: usize,
    anchor: usize,
}

impl Snapshot {
    /// The document, the text, the caret and the selection as they are now
    pub(crate) fn of(w: &Writer) -> Snapshot {
        let sel = w.ed.selection();
        let cursor = w.ed.cursor();
        let anchor = if cursor == sel.end { sel.start } else { sel.end };
        let hf = w.hf_edit.map(|footer| {
            let (sel, cursor) = (w.hf_ed.selection(), w.hf_ed.cursor());
            let anchor = if cursor == sel.end { sel.start } else { sel.end };
            HfPlace { footer, note: w.note_slot, slot: w.hf_slot, cell: w.hf_cell, page: w.hf_page, cursor, anchor }
        });
        Snapshot { doc: w.doc.clone(), text: w.ed.text().to_string(), cursor, anchor, target: w.target, track_base: w.track_base.clone(), hf }
    }
}

impl Writer {
    /// Where the caret that types stands: in the body or a cell, or in the text of a shape or a box
    fn typing_place(&self) -> (usize, Target, Option<(bool, paper::BoxKind, usize)>) {
        match self.shape_text {
            Some(i) => (self.shape_ed.cursor(), self.target, Some((self.box_text, self.box_kind, i))),
            None => (self.ed.cursor(), self.target, None),
        }
    }

    /// Whether the keys go to the search box
    pub(crate) fn find_typing(&self) -> bool {
        self.find_open && self.find_focus
    }

    /// パネル(ヘッダー・置換など)を編集中か。
    /// **パネルの打鍵は文書を変えない**ので、そちらは今までどおり
    /// `Editor` 自身の取り消しに任せる
    pub(crate) fn in_panel(&self) -> bool {
        self.hf_edit.is_some() || self.in_panel_not_hf()
    }

    /// [`Self::in_panel`] without the header and the footer: they are a part of the document, so a
    /// change there is a step of Undo like one in the body
    pub(crate) fn in_panel_not_hf(&self) -> bool {
        self.rp_field.is_some()
            || self.sym_typing()
            || self.dlg.is_some()
            || self.pw_open
            || self.file_field.is_some()
            || self.find_typing()
            || self.cmt_edit
            || self.cmt_name_edit
            || self.open_list.is_some()
            || self.wm_edit
            || self.bm_open
            || self.url_open
            || self.fm_field.is_some()
            || self.tbl_open
            || self.fl_job.is_some()
            || self.rb_open
            || self.eq_open
            || self.sd_open
            || self.chat_open
    }

    /// **文書を変える前に**、いまの姿を控える。
    ///
    /// `typing` が真なら打鍵の一手。直前も打鍵なら控えない(まとめる)。
    /// 控えたら redo は捨てる — 枝分かれした先へは戻れない
    pub(crate) fn checkpoint(&mut self, typing: bool) {
        // What is typed in a header or a footer takes its step in `on_edited`
        if self.in_panel_not_hf() || (typing && self.hf_edit.is_some()) {
            return;
        }
        // A key that protection refuses changes nothing, so it is not a step of Undo and does
        // not end the Redo that waits (the refusal itself is in `on_edited`). In a form only the
        // fields take keys
        if typing && self.prot_mode().is_some() && self.typing_blocked(self.field_near_caret()) {
            return;
        }
        // A run of typing is one step only while the caret stays where the last typing left it
        // (moving it ends the run, and so does a selection, which the key takes away)
        if typing && self.typing_run && self.typing_at == Some(self.typing_place()) && !self.editor_ref().has_selection() {
            return;
        }
        if self.acted {
            return; // この一手ではもう控えた
        }
        // The recorder writes what the step before left, now that a new step begins
        self.rec_flush();
        let now = Snapshot::of(self);
        self.push_checkpoint(now, typing);
    }

    /// A step of undo even while a panel, a dialog or a list is open: for the changes that
    /// such a panel makes to the document itself (a shape's fill, the watermark, a bookmark)
    pub(crate) fn checkpoint_always(&mut self) {
        if self.acted {
            return;
        }
        self.rec_flush();
        let now = Snapshot::of(self);
        self.push_checkpoint(now, false);
    }

    /// [`Self::checkpoint`] for a change that is made first and found to have
    /// changed something only afterwards (updating the fields): `before` is the
    /// state as it was before the change. Does nothing in the cases where
    /// `checkpoint` does nothing
    pub(crate) fn checkpoint_after(&mut self, before: Snapshot) {
        if self.in_panel() || self.acted {
            return;
        }
        self.push_checkpoint(before, false);
    }

    fn push_checkpoint(&mut self, now: Snapshot, typing: bool) {
        self.undo_stack.push(now);
        // 深すぎる控えは持たない(文書を丸ごと持つので)
        const KEEP: usize = 100;
        if self.undo_stack.len() > KEEP {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.typing_run = typing;
        // A step of typing does not mark the key press as taken: the next key press is a step
        // of its own, and a run of typing is joined by `typing_run`
        self.acted = !typing;
    }

    /// 控えを1枚戻す(または進める)
    pub(crate) fn restore(&mut self, s: Snapshot) -> Snapshot {
        let now = Snapshot::of(self);
        let format_was = self.doc.format_name().map(str::to_string);
        self.doc = s.doc;
        // A change of the format is undone with the text: the format is read again
        if self.doc.format_name().map(str::to_string) != format_was {
            self.reload_template();
        }
        self.ed = Editor::new(&s.text);
        let len = self.ed.text().len();
        // The selection comes back with the text, so that the next press hits what was selected
        self.ed.move_to(s.anchor.min(len), false);
        self.ed.move_to(s.cursor.min(len), true);
        self.target = s.target;
        let hf_was = self.hf_edit;
        self.pending_fmt = None;
        if self.track {
            self.track_base = s.track_base.or_else(|| Some(track::TrackBase::of(&self.doc)));
        }
        self.typing_run = false;
        // The next change takes a checkpoint of its own (a stale flag left by the typing that
        // was just undone made the second typing impossible to undo)
        self.acted = false;
        self.pg = self.doc.page.unwrap_or(self.pg);
        // A step of the header or the footer goes on being edited there; a step of the body closes it
        self.hf_edit = None;
        if let Some(h) = s.hf.filter(|_| hf_was.is_some()) {
            self.hf_edit = Some(h.footer);
            self.note_slot = h.note;
            self.hf_page = h.page;
            self.hf_load(h.slot, h.cell);
            let len = self.hf_ed.text().len();
            self.hf_ed.move_to(h.anchor.min(len), false);
            self.hf_ed.move_to(h.cursor.min(len), true);
        }
        self.relayout_keep();
        self.refresh_hf_boxes();
        self.dirty = true;
        now
    }
}

impl Focusable for Writer {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for Writer {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        handler::text_for_range(self, r, actual)
    }
    fn selected_text_range(
        &mut self,
        _ignore: bool,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: handler::selected_range_utf16(self), reversed: false })
    }
    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        handler::marked_range_utf16(self)
    }
    fn unmark_text(&mut self, _w: &mut Window, _cx: &mut Context<Self>) {
        handler::unmark(self);
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A dialog, a panel or a list that has no box to type in takes the letters and drops them
        if self.overlay_open() && std::ptr::eq(self.editor_ref(), &self.ed) {
            return;
        }
        self.letters_start_shape_text(text);
        handler::replace(self, r, text);
        // 打っている間は消さない。消えると打ち間違いに気づきにくくなります
        self.caret_on = true;
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay_open() && std::ptr::eq(self.editor_ref(), &self.ed) {
            return;
        }
        // The first unfinished letters of an input method start the text of a selected shape
        // too, as typed letters do
        self.letters_start_shape_text(text);
        handler::replace_and_mark(self, r, text, sel);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _r: Range<usize>,
        bounds: Bounds<gpui::Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<gpui::Pixels>> {
        Some(self.ime_rect(bounds))
    }
    fn character_index_for_point(
        &mut self,
        _p: gpui::Point<gpui::Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
    fn text_length_utf16(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        Some(handler::text_len_utf16(self))
    }
}

impl Writer {
    /// A shape or a text box is selected and nothing else has the keys: the letters go into it
    fn letters_start_shape_text(&mut self, text: &str) {
        if self.shape_text.is_none() && !self.overlay_open() && !text.is_empty() {
            if let Some(i) = self.shape_sel.filter(|_| self.shape_pick.len() <= 1) {
                self.shape_text_begin(i);
            } else if let Some((kind, i)) = self.draw_sel {
                self.box_text_begin(kind, i);
            }
        }
    }

    /// Where the IME puts its candidate window: the caret as drawn (scroll and
    /// zoom included). `bounds` is the input area, the pane the pages are in.
    /// The rectangle is one pixel wide, because X11 puts the window at its
    /// bottom right corner and macOS under it.
    pub(crate) fn ime_rect(&self, bounds: Bounds<gpui::Pixels>) -> Bounds<gpui::Pixels> {
        let (x, y, pt) = self.caret_xy();
        let sz = pt * 96.0 / 72.0 * self.zoom;
        let pb = self.page_box();
        Bounds::new(
            gpui::point(
                bounds.origin.x + px(pb.px_x(x)),
                bounds.origin.y + px(pb.px_y(y) - sz * view::CARET_TOP),
            ),
            size(px(1.0), px(sz)),
        )
    }
}

mod cmds;
mod cmd_format;
mod cmd_forms;
mod cmd_insert;
mod cmd_review;
mod shapegallery;
mod shapetext;
mod formfield;
mod formdate;
mod formpop;
mod picture;
mod wrapping;
mod listgallery;
mod popups;
mod dk;
mod pagebox;
mod rulerdrag;
mod painter;
mod rib;
mod notetext;
mod nav;
mod findall;
mod review;
mod track;
mod io;
pub(crate) use io::*;
mod py;
mod rec;
pub(crate) use py::*;
mod util;
mod fmtscope;
pub(crate) use util::*;
mod filepage;
mod formatask;
mod textcode;
mod format_ui;
mod msgbox;
mod damaged;
#[cfg(test)]
mod changed_tests;
pub(crate) use msgbox::MsgYes;
mod view;
mod view_lines;
mod view_marks;
mod view_paper;
pub(crate) use view_paper::Shown;
mod view_status;
mod view_top;
mod panels;
mod panel_boxes;
mod panel_sides;
mod panel_small;
mod rpanel;
mod mdpanel;
mod mdpaste;
mod tablemouse;
mod dialogs;
mod search;
mod printpage;
mod shapedefaults;
mod leftpanel;
mod ctxmenu;
mod colours;
mod symbols;
pub(crate) use panels::Panels;
mod doc;
mod keys;
mod drawing_pick;
pub use keys::bind_ui_scale_keys_with;
// RPC はユニックスソケットが設計(この機械の中だけ・ネイティブファースト)。
// Windows ではソケットを開かないが、**捌き手(`rpc::handle`)は OS を問わず
// 組む** — エージェントのパネルが道具の呼びをそこへ流すため(2026-09-04)。
// ソケットを開く `rpc::start` だけが `#[cfg(unix)]`
/// 受け口(JSON 1行)。`officework` からも捌き手を呼びます
pub mod rpc;
mod text;
mod sectraw;
mod borders;
mod colsdlg;
mod linenum;
mod insat;
mod exttable;
mod pages;
mod incr;
mod code;
/// The document as a part of another program's window (Flet's `OfficeworkDoc`)
mod part;
pub use part::PartOptions;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod mdpanel_tests;
#[cfg(test)]
mod mdpaste_tests;
#[cfg(test)]
mod fmtscope_tests;
#[cfg(test)]
mod borders_tests;
#[cfg(test)]
mod colsdlg_tests;
#[cfg(test)]
mod linenum_tests;
#[cfg(test)]
mod insert_tests;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod track_tests;
#[cfg(test)]
mod nav_tests;
#[cfg(test)]
mod notetext_tests;
#[cfg(test)]
mod findall_tests;
#[cfg(test)]
mod notemark_tests;
#[cfg(test)]
mod parapick_tests;
#[cfg(test)]
mod onecontrol_tests;
#[cfg(test)]
mod forms_tests;
#[cfg(test)]
mod formpop_tests;
#[cfg(test)]
mod htmlpanel_tests;
#[cfg(test)]
mod macro_tests;
#[cfg(test)]
mod rp_tests;
#[cfg(test)]
mod sweep_tests;
#[cfg(test)]
mod saved_tests;
#[cfg(test)]
mod web_tests;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod place_tests;
#[cfg(test)]
mod input_real_tests;
#[cfg(test)]
mod input_md_tests;

/// **アプリを起動する。** `main.rs` はこれを呼ぶだけです
/// (2026-08-19 に切り出しました。1つのウィンドウに表と文章の両方を
/// 載せるには、バイナリではなくライブラリである必要があります)。
/// **置きっぱなしの錠は他の人の警告になります。** 最後の保険(表と同じ形)。
///
/// 文章は「編集権」のボタンを押したときだけ錠を取ります。前はそれを
/// 外す道が閉じるときに無く、**押して閉じると錠が残っていました**
/// (2026-08-21。表には前から `Drop` があり、文章だけ抜けていました)。
impl Drop for Writer {
    fn drop(&mut self) {
        self.release_lock();
    }
}

pub fn run() {
    let arg = std::env::args().nth(1).map(PathBuf::from);
    application().with_assets(ui::Icons).run(move |cx: &mut App| {
        ui::init_text_rendering(cx);
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(font_data())])
            .expect("フォント登録");
        // 共通+writer の表と、settings.toml の key.* の上書き(calc と同じ形)
        // **いまの言語をエンジンへ渡す**(2026-08-26)。標準の書体と
        // 大きさは言語で変わるので、これを忘れると日本語の既定で出ます
        ui::init_language();
        cx.bind_keys(ui::bindings_for("writer", "jo_doc"));
        // 前に閉じたときの姿で開く。控えが無ければ既定の大きさで中央に
        let saved = ui::winstate::load("writer");
        let bounds = match saved {
            Some(st) => Bounds::new(gpui::point(px(st.x), px(st.y)), size(px(st.w), px(st.h))),
            None => {
                // Wide enough for the 794 px page plus the right panel, but
                // never larger than the screen (leave room for panels).
                let (mut w, mut h) = (1280.0_f32, 900.0_f32);
                if let Some(d) = cx.primary_display() {
                    let b = d.bounds().size;
                    w = w.min(f32::from(b.width) - 40.0);
                    h = h.min(f32::from(b.height) - 80.0);
                }
                Bounds::centered(None, size(px(w.max(640.0)), px(h.max(480.0))), cx)
            }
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
                let view = cx.new(|cx| Writer::new(arg2.clone(), cx));
                window.focus(&view.focus_handle(cx), cx);
                // Ctrl+= / Ctrl+-(画面の文字の大きさ)。受け口は keys.rs
                keys::bind_ui_scale_keys(&view, cx);
                // **受け口を開く**(2026-08-19)。calc と同じ形で、Python や
                // 外の道具から文書を操れます(Windows ではソケットを作らない)
                #[cfg(unix)]
                rpc::start(view.clone(), cx);
                // **自動復旧の控えを取る見張り**(2026-08-21 の B-3)。
                // 表と同じ形です。原本は上書きしません
                {
                    let v = view.clone();
                    cx.spawn(async move |cx| {
                        loop {
                            // 見に行く間隔は控えの間隔より細かく(短い設定を
                            // 待たせない)。ただし毎秒は回さない
                            let poll =
                                v.update(cx, |w: &mut Writer, _| w.recover_secs.clamp(5, 30));
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(poll))
                                .await;
                            let due = v.update(cx, |w: &mut Writer, _| {
                                w.recover_secs > 0
                                    && w.dirty
                                    && w.recover_at.elapsed().as_secs() >= w.recover_secs
                            });
                            if due {
                                v.update(cx, |w: &mut Writer, cx| w.write_recover(cx));
                            }
                        }
                    })
                    .detach();
                }
                // 動かす・伸ばすたびに控える — 閉じる経路が何本あっても漏れない。
                // 全画面は控えない(次も全画面で開くと出口が分かりにくい)
                view.update(cx, |_, cx| {
                    cx.observe_window_bounds(window, |_, window, _| {
                        let wb = window.window_bounds();
                        if matches!(wb, WindowBounds::Fullscreen(_)) {
                            return;
                        }
                        let b = wb.get_bounds();
                        ui::winstate::save("writer", ui::winstate::WinState {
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
                view
            },
        )
        .unwrap();
        cx.activate(true);
    });
}

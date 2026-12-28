//! **`.sheet.adoc` の往復で落ちる物を数える。**
//!
//! ブックの正本を `.adoc` にする(DESIGN「エンジンは3つに分ける」)なら、
//! 利用者が画面でやったことは往復で戻らないといけません。戻らない物は
//! **黙って落とさず、名前で数えて言う**のが家の作法です。
//!
//! [`write_report`](super::adoc::write_report) は5種類しか見ていませんでした。
//! `Sheet` の持ち物は 55 あります。**見ていない 50 は、落ちても何も言いません。**
//! ここはその穴を機械で数える所です。
//!
//! # 使い方
//!
//! [`round_trip_holes`] が「埋めたのに戻らなかった持ち物の名前」を返します。
//! 穴が埋まるたびに返る数が減ります。
//!
//! # 名前が漏れない仕掛け
//!
//! `Sheet` に持ち物を足したとき、ここの表に足し忘れると**穴が見えなく
//! なります**。それでは道具の意味がないので、[`super::tests`] の
//! `every_sheet_field_is_watched` が `types.rs` を読んで、`pub` の持ち物が
//! 全部この表に載っていることを確かめます。

use crate::book_adoc as adoc;
use book::{
    Book, Cell, CellFormat, CondKind, CondLook, CondOp, CondRule, DefinedName, FreezePane, Pos,
    Scenario, Sheet, SheetImage, SheetShape, TableDef, Validation, Value,
};

/// **見張っている `Sheet` の持ち物の名前。** `types.rs` の `pub` と揃えます。
///
/// 3列目は「往復で戻るか」ではなく「**この道具が埋めるか**」です。
/// 埋めない物には理由を書いてあります。
pub const WATCHED: &[(&str, Watch)] = &[
    ("name", Watch::Body),
    ("cells", Watch::Body),
    ("merges", Watch::Body),
    ("col_mm", Watch::Look),
    ("col_mm_auto", Watch::Skip("数値に合わせて広げた列の幅の控え。開くときに作り直すので、adoc には書かない")),
    ("default_col_mm", Watch::Look),
    ("col_xlsx", Watch::Look),
    ("default_col_xlsx", Watch::Look),
    ("base_col_xlsx", Watch::Skip("xlsx の sheetFormatPr の baseColWidth。列の既定の幅を出すときにだけ使い、adoc には書かない")),
    ("default_row_height", Watch::Look),
    ("default_row_auto", Watch::Skip("xlsx の sheetFormatPr に customHeight を付けない指定(openpyxl の書き方)。xlsx の書き出しだけが使い、adoc には書かない")),
    ("row_collapsed", Watch::Look),
    ("col_collapsed", Watch::Look),
    ("row_height", Watch::Look),
    ("row_height_auto", Watch::Skip("xlsx の customHeight の無い行の印。保存で customHeight を付けないためだけに使い、adoc には書かない")),
    ("row_outline", Watch::Look),
    ("col_outline", Watch::Look),
    ("row_hidden", Watch::Body),
    ("col_hidden", Watch::Body),
    ("filter_hidden", Watch::Skip("絞り込みで隠れている行。画面が計算の前に入れる物で、\n    // 保存には残らない(SUBTOTAL が飛ばす行を知るためだけ)")),
    ("filter", Watch::Skip("シートのオートフィルタの条件と並べ替え。xlsx と ods に書く。adoc にはまだ書かない")),
    ("table_filters", Watch::Skip("表のオートフィルタの条件と並べ替え。xlsx と ods に書く。adoc にはまだ書かない")),
    ("tables", Watch::Body),
    ("style_of", Watch::Skip("xlsx の <c s=\"…\"> の控え。原本の据え置きに使う物で、\n    // adoc は書式を名前で持つ")),
    ("rtl", Watch::Look),
    ("freeze", Watch::Look),
    ("show_gridlines", Watch::Look),
    ("show_formulas", Watch::Look),
    ("zoom_scale", Watch::Look),
    ("hidden", Watch::Look),
    ("phonetic_seg", Watch::Skip("how the <rPh> readings of a cell split its characters, kept only to write an xlsx back the same way; a .sheet.adoc does not hold readings by part")),
    ("phonetic_show", Watch::Skip("cells whose xlsx c@ph asks to show the reading above the text; kept only to write an xlsx back the same way")),
    ("phonetic_look", Watch::Skip("the phonetic settings of a cell (kind of characters, alignment, font), from the phoneticPr of its xlsx string; kept only to write an xlsx back the same way, a .sheet.adoc does not hold readings")),
    ("very_hidden", Watch::Skip("xlsx state=\"veryHidden\" (hidden from the Unhide list). Read from an xlsx and written back to it; a .sheet.adoc keeps only hidden")),
    ("tab_color", Watch::Look),
    ("protected", Watch::Look),
    ("protect_key", Watch::Skip("password hash of the sheet protection; xlsx and ods keep it, the adoc does not write it")),
    ("protect_allow", Watch::Look),
    // 範囲ごとの保護(2026-08-30)
    ("protect_ranges", Watch::Look),
    ("read_charts", Watch::Skip("the chart parts of an xlsx, carried as they were read with their values brought up to date at a save; the adoc does not write them. A copied sheet turns them into plain shapes (`copy_of_sheet`), Undo clones them")),
    ("anchor_kind", Watch::Skip("how each drawing of an xlsx is held by its cells (editAs, 20.5.2.33), read from the file and used when rows and columns move; the adoc does not write those drawings")),
    ("protect_range_keys", Watch::Skip("password hash and owners of a protected range (xlsx protectedRange, 18.3.1.79); xlsx keeps it as read, the adoc does not write it. A copy of a sheet and Undo clone it")),
    ("names", Watch::Body),
    ("links", Watch::Body),
    ("link_tips", Watch::Skip("リンクのポップアップのヒント。xlsx と ods に書く。adoc にはまだ書かない")),
    ("comments", Watch::Body),
    ("cond", Watch::Body),
    ("validations", Watch::Body),
    ("scenarios", Watch::Body),
    ("landscape", Watch::Look),
    ("paper_size", Watch::Look),
    ("margins_mm", Watch::Look),
    ("kept_objects", Watch::Skip("Objects an ods holds that the model does not understand (charts), kept only to write the ods back; the adoc does not hold them")),
    ("hf_margins_mm", Watch::Skip("How far the header and footer sit from the paper edge (xlsx pageMargins header/footer). Read and written by xlsx and ods; the adoc template does not hold it")),
    ("print_areas", Watch::Body),
    ("print_scale", Watch::Look),
    ("fit_to_w", Watch::Look),
    ("fit_to_h", Watch::Look),
    ("row_breaks", Watch::Look),
    ("col_breaks", Watch::Look),
    ("print_gridlines", Watch::Look),
    ("print_headings", Watch::Look),
    ("h_centered", Watch::Look),
    ("v_centered", Watch::Look),
    ("print_title_rows", Watch::Look),
    ("print_title_cols", Watch::Look),
    ("header", Watch::Look),
    ("footer", Watch::Look),
    ("header_even", Watch::Look),
    ("footer_even", Watch::Look),
    ("header_first", Watch::Look),
    ("footer_first", Watch::Look),
    ("hf_diff_odd_even", Watch::Look),
    ("hf_diff_first", Watch::Look),
    ("hf_fixed", Watch::Skip("the header of an xlsx keeps its size at any scale; the template does not hold it yet")),
    ("hf_own_margins", Watch::Skip("the header of an xlsx does not follow the margins; only the save of the xlsx uses it")),
    ("shapes", Watch::Aside),
    ("images", Watch::Aside),
    ("phonetics", Watch::Body),
    // ここから下は**埋めません**。理由つき。
    ("rich_runs", Watch::Body),
    ("shapes_new", Watch::Skip("shapes と同じ物。保存で shapes に合流する")),
    ("images_new", Watch::Skip("images と同じ物。保存で images に合流する")),
    ("py_stamp", Watch::Skip("Python を走らせた印。開き直せば計算し直す")),
    ("spills", Watch::Skip("計算の跡。式から作り直る")),
    ("spilled", Watch::Skip("which cells the arrays filled; made again by every calculation")),
    ("dim", Watch::Skip("読んだときの大きさ。中身から作り直る")),
    ("seen", Watch::Skip("読んだときの大きさ。中身から作り直る")),
    ("cse", Watch::Body),
    ("file_values", Watch::Skip("values an opened file gave its formulas; .sheet.adoc holds no values")),
    ("full_calc_on_load", Watch::Skip("xlsx の「開くときに計算する」の指定。.sheet.adoc は開くたびに計算する")),
    // The rows of a large table are in the Parquet file, so the text brings back only the
    // columns (name, type, number format); see `data_pair`.
    ("data", Watch::Body),
    ("data_file", Watch::Body),
    ("theme_colors", Watch::Skip("xlsx のテーマの色の指定。xlsx の保存だけが使う")),
    ("dv_window", Watch::Skip("xlsx のデータの入力規則の入力メッセージの位置。xlsx の保存だけが使う")),
    ("comment_keep", Watch::Skip("xlsx のコメントの文字ごとの書体の原文。xlsx の保存だけが使う")),
    ("comment_vml", Watch::Skip("xlsx のコメントの吹き出しの位置と大きさの原文。xlsx の保存だけが使う")),
    ("link_display", Watch::Skip("xlsx のハイパーリンクの表示文字。xlsx の保存だけが使う")),
    ("dv_extra", Watch::Skip("xlsx のデータの入力規則の、モデルが持たない属性。xlsx の保存だけが使う")),
    ("sheet_pr", Watch::Skip("xlsx の sheetPr の、モデルが持たない属性(codeName など)。xlsx の保存だけが使う")),
    ("outline_pr", Watch::Skip("xlsx のアウトラインの集計行・列の位置。xlsx の保存だけが使う")),
    ("page_setup_pr", Watch::Skip("xlsx の pageSetUpPr の、モデルが持たない属性。xlsx の保存だけが使う")),
    ("data_consolidate", Watch::Skip("xlsx の統合の設定の原文。xlsx の保存だけが使う")),
    ("view_children", Watch::Skip("xlsx の表示の、選択セルと分割枠の原文。xlsx の保存だけが使う")),
    ("file_id", Watch::Skip("the number of the sheet in an xlsx; only its save uses it")),
    ("chartsheet", Watch::Skip("xlsx のグラフシートの印。xlsx の保存だけが使う")),
    ("cond_raw", Watch::Skip("xlsx の条件付き書式のうち、読めなかった規則の原文。xlsx の保存だけが使う")),
    ("cond_x14_raw", Watch::Skip("xlsx の Excel 2010 以降の条件付き書式の原文。xlsx の保存だけが使う")),
    ("ignored_errors", Watch::Skip("xlsx の無視するエラーの原文。xlsx の保存だけが使う")),
    ("col_fmt", Watch::Look),
    ("row_fmt", Watch::Look),
    ("base_fmt", Watch::Look),
    ("col_xf", Watch::Skip("xlsx の列の書式の番号。原本の据え置きに使う物で、adoc は書式を名前で持つ")),
    ("default_col_xf", Watch::Skip("xlsx の列の既定の書式の番号。原本の据え置きに使う物")),
    ("row_xf", Watch::Skip("xlsx の行の書式の番号。原本の据え置きに使う物")),
    ("view_extra", Watch::Skip("xlsx の表示のオプションの原文。xlsx の保存だけが使う")),
    ("phonetic_pr", Watch::Skip("xlsx のふりがなの設定の原文。xlsx の保存だけが使う")),
    ("ext_raw", Watch::Skip("the extensions of an xlsx sheet as the file wrote them (sparklines); drawn and saved from the text")),
    ("table_keep", Watch::Skip("xlsx のテーブルの、読めなかった設定の原文。xlsx の保存だけが使う")),
];

/// 見張り方 — この持ち物を**どこへ持つか**。
///
/// 決めは「**意味は `.sheet.adoc`・見た目は `.tmpl.adoc`**」です
/// (docs/design/calc.ja.adoc「calc の adoc 形式」2026-08-18 発注者)。
/// 分け方に迷ったら「別のブックにこの設定を使い回せるか」で決めます —
/// 使い回せるなら見た目、そのブック固有なら意味です。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Watch {
    /// `.sheet.adoc` が持つ(意味)
    Body,
    /// `.tmpl.adoc` が持つ(見た目)
    Look,
    /// 隣のファイルに出す(絵の実体)
    Aside,
    /// 埋めない。計算の跡や重複など、往復で戻らなくてよい物
    Skip(&'static str),
}

impl Watch {
    /// 埋めて確かめる物か
    pub fn is_filled(self) -> bool {
        !matches!(self, Watch::Skip(_))
    }

    /// 帳簿に出すときの行き先の名前
    pub fn where_to(self) -> &'static str {
        match self {
            Watch::Body => ".sheet.adoc(意味)",
            Watch::Look => ".tmpl.adoc(見た目)",
            Watch::Aside => "隣のファイル(絵の実体)",
            Watch::Skip(_) => "持たない",
        }
    }
}

/// **`Book` の持ち物。** シートの外側にある物です。
pub const WATCHED_BOOK: &[(&str, Watch)] = &[
    ("sheets", Watch::Body),
    ("file_sheets", Watch::Skip("the numbers of the sheets in the xlsx that was read; only its save uses them")),
    ("last_file_id", Watch::Skip("the highest number of a sheet in an xlsx; only its save uses it")),
    ("props", Watch::Body),
    ("theme", Watch::Look),
    ("default_font", Watch::Skip("ブックの標準の書体。**列幅を紙の長さに直すための物差し**で\n    // (2026-08-31)、セルの書式ではありません。xlsx の styles.xml から読むだけ\n    // なので、adoc に書く所がありません")),
    ("macro_parts", Watch::Skip("読んだファイルに入っていたマクロの名前。実行せず、書かず、保存で失われると言うための控えで、\n    // adoc に居場所は無い")),
    ("print_as_libreoffice", Watch::Skip("ods を読んだときに立てる、印刷の規則の旗。ファイルの中身ではなく、\n    // 読み込んだ形式から決まる")),
    ("names_raw", Watch::Skip("definedName texts of an xlsx that are not a plain area. A .sheet.adoc holds the usable ones as `=formula` rows of [.names] (book_adoc/names.rs) and an ods as named expressions; hidden, macro, #REF! and external ones are not written")),
    ("named_styles", Watch::Look),
    ("named_styles_new", Watch::Look),
    ("scripts", Watch::Skip("古いブックに載っていた Python。**保存では書き戻さない**\n    // 決め(2026-08-09 発注者)なので、往復しないのが正しい")),
    ("pivots", Watch::Body),
    ("carried_pivots", Watch::Skip("pivot tables of another program that PivotDef cannot express; their xlsx parts are carried, and the adoc has no place for them")),
    ("calc_manual", Watch::Body),
    ("calc_iter", Watch::Body),
    ("full_calc_on_load", Watch::Skip("xlsx's request to calculate on load; a .sheet.adoc is always calculated")),
    ("r1c1", Watch::Look),
    ("read_only_rec", Watch::Body),
    // ブックの構造の保護(2026-08-30)
    ("lock_structure", Watch::Body),
    ("lock_key", Watch::Skip("password hash of the workbook protection; xlsx and ods keep it, the adoc does not write it")),
    ("date1904", Watch::Body),
    ("platform", Watch::Skip("読み込みの設定(Windows か Mac か)。ファイルの中身ではない")),
    ("col_basis", Watch::Skip("列の幅を mm に直す換算。読み込みの設定と既定の書体から作り直る。\n    // adoc では、桁の幅(px)をテンプレートの頭の `:digit-width-px:` が持つ(2026-12-16)")),
    ("time_zone", Watch::Skip("読み込みの設定(タイムゾーン)。まだ xlsx には書かない")),
    ("changes", Watch::Body),
    ("format", Watch::Body),
    ("path", Watch::Skip("開いた場所。ファイルの中身ではない")),
    ("text_source", Watch::Skip("The source text a .sheet.adoc was read from, kept so that a save writes unchanged lines as they were; it is not workbook content")),
];

/// **持ち物を全部埋めたブック。** 往復で何が落ちるかを測る材料です。
pub fn filled_book() -> Book {
    let mut b = Book::new();
    b.sheets.clear();
    b.sheets.push(filled_sheet("売上台帳"));

    b.props.title = "四月の売上".into();
    b.props.creators = vec!["総務課".into()];
    b.theme = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
    b.names_raw = vec!["<definedName name=\"税率\">0.1</definedName>".into()];
    b.named_styles = vec![("見出し".into(), Some(3), CellFormat { bold: true, ..Default::default() })];
    b.named_styles_new = vec![("合計".into(), CellFormat { bold: true, ..Default::default() })];
    b.scripts = vec![("集計.py".into(), "print(1)".into())];
    b.calc_manual = true;
    b.calc_iter = Some((50, 0.001));
    b.r1c1 = true;
    b.read_only_rec = true;
    b.lock_structure = true;
    b.date1904 = true;
    b.format = Some("月次".into());
    b
}

/// 持ち物を全部埋めた1枚。
pub fn filled_sheet(name: &str) -> Sheet {
    let at = |a: &str| Pos::parse(a).expect("番地");
    let mut s = Sheet::new(name);

    s.set(at("A1"), Cell { value: Value::Text("品名".into()), ..Default::default() });
    s.set(at("B1"), Cell { value: Value::Text("金額".into()), ..Default::default() });
    s.set(at("A2"), Cell { value: Value::Text("ボールペン".into()), ..Default::default() });
    s.set(at("B2"), Cell { value: Value::Number(1200.0), ..Default::default() });
    s.set(at("B3"), Cell { formula: Some("SUM(B2:B2)".into()), ..Default::default() });
    // **書式つきのセル。** いまいちばん大きい落とし物
    s.set(at("A1"), Cell {
        value: Value::Text("品名".into()),
        fmt: CellFormat { bold: true, ..Default::default() },
        ..Default::default()
    });

    s.merges = vec![(at("D1"), at("E1"))];
    s.cse.insert(at("B3"), (1, 1));
    s.comments.insert(at("A2"), "確認する".into());
    let bs = book::ColBasis::default();
    s.set_col_xlsx(0, 18.5, &bs);
    s.set_default_col_xlsx(8.43, &bs);
    s.default_row_height = Some(13.5);
    s.row_collapsed.insert(4);
    s.col_collapsed.insert(4);
    s.row_height.insert(0, 24.0);
    s.row_outline.insert(3, 1);
    s.col_outline.insert(3, 1);
    s.set(Pos::new(8, 8), Cell::input("abcdef"));
    s.rich_runs.insert(Pos::new(8, 8), vec![book::RichRun { text: "abcd".into(), ..Default::default() }, book::RichRun { text: "ef".into(), bold: Some(true), ..Default::default() }]);
    s.col_fmt.insert(4, CellFormat { fill: Some("FFFF00".into()), ..Default::default() });
    s.row_fmt.insert(6, CellFormat { bold: true, ..Default::default() });
    s.base_fmt = Some(CellFormat { valign: book::VAlign::Middle, ..Default::default() });
    s.row_hidden.insert(5);
    s.col_hidden.insert(5);
    s.tables = vec![TableDef {
        name: "売上".into(), a: at("A1"), b: at("B3"), header: true, ..Default::default()
    }];
    s.style_of.insert(at("A2"), 3);
    s.rtl = true;
    s.freeze = Some(FreezePane { frozen_rows: 1, frozen_columns: 0 });
    s.show_gridlines = Some(false);
    s.show_formulas = Some(true);
    s.zoom_scale = Some(120);
    s.hidden = true;
    s.tab_color = Some("4472C4".into());
    s.protected = true;
    s.protect_allow.sort = true;
    s.protect_ranges = vec![("入力欄".into(), "B2:D10".into())];
    s.names = vec![DefinedName { name: "税率".into(), range: "$A$1".into(), scoped: true }];
    s.links.insert(at("A2"), "https://example.jp".into());
    s.cond = vec![CondRule {
        range: (at("B2"), at("B3")),
        kind: CondKind::Cmp(CondOp::Gt, 1000.0),
        look: CondLook { bold: Some(true), ..Default::default() },
    }];
    s.validations = vec![Validation {
        range: (at("B2"), at("B3")),
        kind: "whole".into(),
        op: "between".into(),
        formula: "0".into(),
        formula2: "10000".into(),
        input_msg: None,
        error_msg: None,
        allow_blank: true,
        hide_arrow: false,
    }];
    s.scenarios = vec![Scenario {
        name: "強気".into(), cells: vec![(at("B2"), "2000".into())], comment: String::new(),
    }];
    s.landscape = true;
    s.paper_size = Some(9);
    s.margins_mm = Some((20.0, 20.0, 25.0, 25.0));
    s.print_areas = vec![(at("A1"), at("B3"))];
    s.print_scale = Some(90);
    s.fit_to_w = Some(1);
    s.fit_to_h = Some(0);
    s.row_breaks = vec![10];
    s.col_breaks = vec![4];
    s.print_gridlines = true;
    s.h_centered = true;
    s.v_centered = true;
    s.print_headings = true;
    s.print_title_rows = Some((0, 0));
    s.print_title_cols = Some((0, 0));
    s.header = Some("&C四月の売上".into());
    s.footer = Some("&C&P / &N".into());
    s.header_even = Some("&L偶数".into());
    s.footer_even = Some("&L偶数".into());
    s.header_first = Some("&L初頁".into());
    s.footer_first = Some("&L初頁".into());
    s.hf_diff_odd_even = true;
    s.hf_diff_first = true;
    s.shapes = vec![SheetShape { kind: "rect".into(), ..Default::default() }];
    s.images = vec![SheetImage {
        file: String::new(),
        look: Default::default(),
        at: at("D5"), dx_px: 0.0, dy_px: 0.0, width_px: 96.0, height_px: 96.0,
        data: vec![0x89, b'P', b'N', b'G'],
        z: 0,
    }];
    s.phonetics.insert(at("A2"), "ボールペン".into());
    s
}

/// **往復で戻らなかった持ち物を、行き先ごとにまとめて日本語で出す。**
///
/// 作業の順を決めるための一覧です。`cargo test -p typeset -- --nocapture
/// holes_count` で読めます。
pub fn report() -> String {
    let holes = round_trip_holes();
    let mut out = String::new();
    for (dest, title) in [
        (Watch::Body, ".sheet.adoc が持つべき物(意味)"),
        (Watch::Look, ".tmpl.adoc が持つべき物(見た目)"),
        (Watch::Aside, "隣のファイルに出す物(絵の実体)"),
    ] {
        let mine: Vec<&str> = holes
            .iter()
            .copied()
            .filter(|n| where_of(n) == dest)
            .collect();
        if mine.is_empty() {
            continue;
        }
        out.push_str(&format!("{title} — {} 件\n", mine.len()));
        for n in mine {
            out.push_str(&format!("  {n}\n"));
        }
    }
    if out.is_empty() {
        out.push_str("落ちる物はありません。\n");
    }
    out
}

/// その持ち物の行き先。表に無ければ「持たない」。
pub fn where_of(name: &str) -> Watch {
    WATCHED
        .iter()
        .chain(WATCHED_BOOK.iter())
        .find(|(n, _)| *n == name)
        .map(|(_, w)| *w)
        .unwrap_or(Watch::Skip("表に無い"))
}

/// **往復で戻らなかった持ち物の名前。** テンプレートも通します。
///
/// 返る並びは `WATCHED` の順です。`Watch::Skip` の物は見ません。
pub fn round_trip_holes() -> Vec<&'static str> {
    let before = filled_book();
    let tmpl = crate::booktmpl::from_book(&before);

    let src = adoc::write(&before);
    let (mut after, _) = adoc::parse(&src).expect("自分で書いた adoc が読めない");
    let tsrc = crate::booktmpl::write(&tmpl);
    let back = crate::booktmpl::parse(&tsrc).expect("自分で書いたテンプレートが読めない");
    crate::booktmpl::apply(&back, &mut after);

    let mut out = Vec::new();
    for (name, w) in WATCHED_BOOK {
        if !w.is_filled() || name == &"sheets" {
            continue;
        }
        if !same_book_field(name, &before, &after) {
            out.push(*name);
        }
    }
    let (a, b) = match (before.sheets.first(), after.sheets.first()) {
        (Some(a), Some(b)) => (a, b),
        _ => {
            out.push("sheets");
            return out;
        }
    };
    let (da, db) = data_pair();
    for (name, w) in WATCHED {
        if !w.is_filled() {
            continue;
        }
        let same = match *name {
            "data" => same_data(&da, &db),
            "data_file" => da.data_file.as_ref().map(|f| (&f.path, &f.attrs)) == db.data_file.as_ref().map(|f| (&f.path, &f.attrs)),
            _ => same_sheet_field(name, a, b),
        };
        if !same {
            out.push(*name);
        }
    }
    out
}

/// A large-table sheet with a data file, before and after the text. The text has no rows
/// (they are in the Parquet file), so `data` is compared by what the text keeps: the names,
/// kinds and number formats of the columns.
fn data_pair() -> (Sheet, Sheet) {
    let mut s = Sheet::new("大表");
    let mut amount = book::ColumnSpec::new("金額", book::ColumnValues::Number(vec![Some(1200.0)]));
    amount.fmt.number_format = Some("#,##0".into());
    let mut day = book::ColumnSpec::new("日付", book::ColumnValues::Number(vec![Some(46000.0)]));
    day.fmt.number_format = Some("yyyy/m/d".into());
    s.set_data(
        book::DataTable::from_columns(vec![
            day,
            amount,
            book::ColumnSpec::new("品名", book::ColumnValues::Text(vec![Some("ボールペン".into())])),
            book::ColumnSpec::new("済", book::ColumnValues::Logical(vec![Some(true)])),
        ])
        .expect("columns"),
    );
    s.data_file = Some(book::DataFile { path: "data/決算-大表.parquet".into(), attrs: String::new(), missing: false });
    let mut b = Book::new();
    b.sheets.clear();
    b.sheets.push(s.clone());
    let (back, _) = adoc::parse(&adoc::write(&b)).expect("the text written here cannot be read");
    (s, back.sheets.into_iter().next().expect("sheet"))
}

/// The columns of two large tables are the same (names, kinds, number formats)
fn same_data(a: &Sheet, b: &Sheet) -> bool {
    let (Some(x), Some(y)) = (&a.data, &b.data) else { return false };
    x.cols() == y.cols()
        && (0..x.cols()).all(|c| {
            x.name(c) == y.name(c)
                && x.kind(c) == y.kind(c)
                && x.format(c).and_then(|f| f.number_format.as_ref()) == y.format(c).and_then(|f| f.number_format.as_ref())
        })
}

fn same_book_field(name: &str, a: &Book, b: &Book) -> bool {
    match name {
        // BookProps は PartialEq を持たないので、画面に出る欄だけ比べます
        "props" => a.props.title == b.props.title && a.props.creators == b.props.creators,
        "theme" => a.theme == b.theme,
        // **2つは xlsx の索引を持つかどうかで分かれているだけ**なので、
        // 名前と書式の組として合わせて比べます
        "named_styles" | "named_styles_new" => {
            let set = |b: &Book| {
                let mut v: Vec<(String, CellFormat)> = b
                    .named_styles
                    .iter()
                    .map(|(n, _, f)| (n.clone(), f.clone()))
                    .chain(b.named_styles_new.iter().cloned())
                    .collect();
                v.sort_by(|x, y| x.0.cmp(&y.0));
                v
            };
            set(a) == set(b)
        }
        "pivots" => a.pivots.len() == b.pivots.len(),
        "calc_manual" => a.calc_manual == b.calc_manual,
        "calc_iter" => a.calc_iter == b.calc_iter,
        "r1c1" => a.r1c1 == b.r1c1,
        "read_only_rec" => a.read_only_rec == b.read_only_rec,
        "lock_structure" => a.lock_structure == b.lock_structure,
        "date1904" => a.date1904 == b.date1904,
        "format" => a.format == b.format,
        "changes" => a.changes.len() == b.changes.len(),
        _ => panic!("見張りの表にあるのに比べ方が無い: {name}"),
    }
}

fn same_sheet_field(name: &str, a: &Sheet, b: &Sheet) -> bool {
    match name {
        "name" => a.name == b.name,
        // **式と値の両方**。式が正本なので、式が戻れば値は計算で作れます
        "cells" => {
            a.cells.len() == b.cells.len()
                && a.cells.iter().all(|(p, c)| {
                    b.cells.get(p).is_some_and(|d| c.formula == d.formula && c.fmt == d.fmt)
                })
        }
        "merges" => a.merges == b.merges,
        "col_mm" => a.col_mm == b.col_mm,
        "default_col_mm" => a.default_col_mm == b.default_col_mm,
        "col_xlsx" => a.col_xlsx == b.col_xlsx,
        "default_col_xlsx" => a.default_col_xlsx == b.default_col_xlsx,
        "default_row_height" => a.default_row_height == b.default_row_height,
        "row_collapsed" => a.row_collapsed == b.row_collapsed,
        "col_collapsed" => a.col_collapsed == b.col_collapsed,
        "row_height" => a.row_height == b.row_height,
        "row_outline" => a.row_outline == b.row_outline,
        "col_outline" => a.col_outline == b.col_outline,
        "rich_runs" => a.rich_runs == b.rich_runs,
        "col_fmt" => a.col_fmt == b.col_fmt,
        "row_fmt" => a.row_fmt == b.row_fmt,
        "base_fmt" => a.base_fmt == b.base_fmt,
        "row_hidden" => a.row_hidden == b.row_hidden,
        "col_hidden" => a.col_hidden == b.col_hidden,
        "tables" => a.tables == b.tables,
        "rtl" => a.rtl == b.rtl,
        "freeze" => a.freeze == b.freeze,
        "show_gridlines" => a.show_gridlines == b.show_gridlines,
        "show_formulas" => a.show_formulas == b.show_formulas,
        "zoom_scale" => a.zoom_scale == b.zoom_scale,
        "hidden" => a.hidden == b.hidden,
        "tab_color" => a.tab_color == b.tab_color,
        "protected" => a.protected == b.protected,
        "protect_allow" => a.protect_allow == b.protect_allow,
        "protect_ranges" => a.protect_ranges == b.protect_ranges,
        "cse" => a.cse == b.cse,
        "names" => a.names == b.names,
        "links" => a.links == b.links,
        "comments" => a.comments == b.comments,
        "cond" => a.cond == b.cond,
        "validations" => a.validations == b.validations,
        "scenarios" => a.scenarios == b.scenarios,
        "landscape" => a.landscape == b.landscape,
        "paper_size" => a.paper_size == b.paper_size,
        "margins_mm" => a.margins_mm == b.margins_mm,
        "print_areas" => a.print_areas == b.print_areas,
        "print_scale" => a.print_scale == b.print_scale,
        "fit_to_w" => a.fit_to_w == b.fit_to_w,
        "fit_to_h" => a.fit_to_h == b.fit_to_h,
        "row_breaks" => a.row_breaks == b.row_breaks,
        "col_breaks" => a.col_breaks == b.col_breaks,
        "print_gridlines" => a.print_gridlines == b.print_gridlines,
        "print_headings" => a.print_headings == b.print_headings,
        "h_centered" => a.h_centered == b.h_centered,
        "v_centered" => a.v_centered == b.v_centered,
        "print_title_rows" => a.print_title_rows == b.print_title_rows,
        "print_title_cols" => a.print_title_cols == b.print_title_cols,
        "header" => a.header == b.header,
        "footer" => a.footer == b.footer,
        "header_even" => a.header_even == b.header_even,
        "footer_even" => a.footer_even == b.footer_even,
        "header_first" => a.header_first == b.header_first,
        "footer_first" => a.footer_first == b.footer_first,
        "hf_diff_odd_even" => a.hf_diff_odd_even == b.hf_diff_odd_even,
        "hf_diff_first" => a.hf_diff_first == b.hf_diff_first,
        "shapes" => a.shapes.len() == b.shapes.len(),
        "images" => a.images.len() == b.images.len(),
        "phonetics" => a.phonetics == b.phonetics,
        // `data` and `data_file` are compared on a large-table sheet of their own (`data_pair`)
        "data" | "data_file" => true,
        _ => panic!("見張りの表にあるのに比べ方が無い: {name}"),
    }
}

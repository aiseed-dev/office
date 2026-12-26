//! writer の画面のパネル(検索・しおり・履歴・ルビ・校正…)。
//! view.rs の render からの**純移動**(2026-08-12 部屋割りの5歩目 —
//! calc の picks.rs に当たる部屋)。挙動と文言は一切変えない。
//! render が使う色(テーマ)だけを引数で受け取り、評価の順も元のまま。

use crate::*;

/// 外側の柱の幅(px)。アイコン1つぶん(calc の RAIL と揃える)
const RAIL: f32 = 34.0;
/// The width of the right panel when it is open (px)
pub(crate) const RP_PANEL_W: f32 = 208.0 + RAIL;
/// The width of the right panel when only its strip of icons shows (px)
pub(crate) const RP_FOLDED_W: f32 = RAIL + 4.0;

/// render に返すパネルの束。欄の名前は view.rs にあった let の名前そのもの
pub(crate) struct Panels {
    pub find_panel: Option<gpui::Div>,
    pub cmt_panel: Option<gpui::Div>,
    pub wm_panel: Option<gpui::Div>,
    pub bm_panel: Option<gpui::Div>,
    /// スタイルの新設(ネイティブ文書だけ)
    pub style_new_panel: Option<gpui::Div>,
    pub hist_panel: Option<gpui::Div>,
    pub chat_panel: Option<gpui::Div>,
    pub pw_panel: Option<gpui::Div>,
    pub url_panel: Option<gpui::Div>,
    pub fm_panel: Option<gpui::Div>,
    pub nav_panel: Option<gpui::Div>,
    /// 右パネル(柱つき。中身の側が巻ける)
    pub rp_panel: Option<gpui::Div>,
    pub lk_panel: Option<gpui::Div>,
    pub sd_panel: Option<gpui::Div>,
    pub rb_panel: Option<gpui::Div>,
    pub eq_panel: Option<gpui::Div>,
    pub xr_panel: Option<gpui::Div>,
    /// 一覧は4つとも `ui::picklist` が描きます(窓の根へ置きます。
    /// 記号はマス目の並び)
    pub font_panel: Option<gpui::Stateful<gpui::Div>>,
    pub size_panel: Option<gpui::Stateful<gpui::Div>>,
    pub style_panel: Option<gpui::Stateful<gpui::Div>>,
    pub symbol_panel: Option<gpui::Div>,
    /// The Symbol window (floating, not modal)
    pub sym_win: Option<gpui::Div>,
    /// 表の大きさを打つ欄(2026-08-25)
    pub tbl_panel: Option<gpui::Div>,
    /// 一覧の仕事の欄(2026-08-26)
    pub fl_panel: Option<gpui::Div>,
    /// この機械の標準の書体を選ぶ一覧(2026-08-26)
    pub user_font_panel: Option<gpui::Stateful<gpui::Div>>,
    /// 日付の形の一覧(2026-08-25)
    pub date_panel: Option<gpui::Stateful<gpui::Div>>,
    /// 書き出す形の一覧(2026-08-25)
    pub export_panel: Option<gpui::Stateful<gpui::Div>>,
    pub proof_panel: Option<gpui::Div>,
}

impl Writer {
    /// Whether the font name or size list has a row for the value the ribbon box shows.
    /// Euro-Office highlights no row when the current font is not installed.
    pub(crate) fn current_row_exists(&self, kind: &str) -> bool {
        let items = self.list_items(kind);
        if kind == "fontname" {
            let shown = self.font_now();
            items.iter().any(|(k, _)| *k == shown)
        } else {
            let now = self.size_now();
            items.iter().any(|(k, _)| k.parse::<f32>().is_ok_and(|v| (v - now).abs() < 0.01))
        }
    }

    /// パネルに焦点があり、木への打鍵を受けるか。編集の欄が開いている
    /// 間は受けない(矢印はそちらの物)
    pub(crate) fn fl_takes_keys(&self) -> bool {
        self.fl_focus
            && self.rp_open
            && self.rp_tab == 3
            && !self.chat_open
            && self.fl_job.is_none()
    }

    /// 木で選ばれている物を開く(Enter)。フォルダなら開閉
    pub(crate) fn fl_open_selected(&mut self) {
        let Some(p) = self.fl_tree.selected.clone() else { return };
        if p.is_dir() {
            self.fl_tree.toggle(&p);
            return;
        }
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let kind = ui::folder::kind_of(&name);
        self.remember_folder();
        if !kind.can_open() {
            self.status = ui::open_listed_file(&p).into();
            return;
        }
        if self.embedded || kind.is_sheet() {
            self.open_request = Some(p);
        } else {
            self.open_in_tab(p);
        }
    }

    /// パネルを全部組む(順番は view.rs にあった時のまま)。
    /// 色は render のテーマの束 — パネルが使う6つだけを受け取る
    #[allow(clippy::too_many_arguments)] // 色は6つとも別物。束ねると呼ぶ側から見えない
    pub(crate) fn panels(
        &mut self,
        dk: bool,
        th_btn: gpui::Rgba,
        th_btn_hover: gpui::Rgba,
        th_cmd_border: gpui::Rgba,
        th_status: gpui::Rgba,
        th_top_fg: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> Panels {
        // 置換のパネル
        let find_panel = self.find_panel(cx);

        // コメントのパネルと、カーソルの段落のコメントの一覧
        let cmt_panel = self.cmt_panel(dk, cx);

        // 透かしのパネル
        let wm_panel = self.wm_panel(cx);

        // しおりのパネル(名前の入力欄+一覧)
        // **スタイルの新設**(2026-08-16)。ネイティブ文書で見た目を直に
        // 変えようとしたときに出る。名前を付けるとテンプレートに入り、
        // 同じスタイルの所が一度に変わる — 直接書式より楽な道にする
        let style_new_panel = self.style_new_panel(cx);

        let bm_panel = self.bm_panel(cx);

        // バージョン履歴のパネル(控えの一覧。押すと名無しの複製で開く)
        let hist_panel = self.hist_panel(cx);

        // チャットのパネル(申し送り帳の最近の行+入力欄)
        let chat_panel = self.chat_panel(cx);

        // パスワードのパネル(伏せ字)。**開くときだけ出ます** —
        // 暗号化を掛けるボタンは 2026-08-18 に外しました
        let pw_panel = self.pw_panel();

        // URL のパネル(JS なしの閲覧の入口)
        let url_panel = self.url_panel();

        // 記入のパネル(HTML の form。欄を押して打ち、送信で送る)
        let fm_panel = self.fm_panel(cx);

        // 左パネル(本家のナビゲーション)。見出し / コメント / 検索
        let nav_panel = self.nav_panel(dk, cx);

        // 右パネル(本家の設定パネル)。**いる場所の設定を、その場で直す**
        let rp_panel = self.rp_panel(dk, th_btn, th_btn_hover, th_cmd_border, th_status, th_top_fg, cx);

        // リンクのパネル(押すと辿る。公開 Web も見える — JS は実行しない)
        let lk_panel = self.lk_panel(cx);

        // 記入欄の選択肢を聞くパネル
        let sd_panel = self.sd_panel();

        // ルビのパネル(読みの入力)
        let rb_panel = self.rb_panel();

        // 数式のパネル(LaTeX を打つ)。**組むのはエンジン(typst + mitex)**。
        // 打った原文は絵と一緒に残る
        let eq_panel = self.eq_panel();

        // 相互参照のパネル(しおり一覧 → 文字/ページを挿す。更新もここ)
        let xr_panel = self.xr_panel(cx);

        // フォントの一覧。この機械にある日本語の書体だけ
        // **一覧は3つとも ui::picklist が描きます**(2026-08-20。DESIGN
        // 「リボンのドロップダウンを1つの仕組みにする」の手順2)。
        //
        // 前は3つそれぞれが自前で描いていて、出る場所も左上の決め打ち
        // (left 16 / top 8)でした。押したボタンの真下に出す決め
        // (2026-08-15 発注者)が表の画面にしか効いていませんでした。
        //
        // *置き場も変えます。* この層は編集の面の中にいたので、リボンの
        // 高さぶん下から始まっていました。窓の根へ移して、ボタンの箱
        // (`btn_box`。窓の座標)をそのまま使えるようにします
        // **開いているのは多くて1つ。**鍵をそのまま渡します(2026-08-22)
        // No list open: the next one starts at its top
        if self.open_list.is_none() {
            self.list_scroll.reset();
        }
        let font_panel = (self.open_list == Some("fontname"))
            .then(|| self.draw_list("fontname", cx));
        let size_panel = (self.open_list == Some("fontsize"))
            .then(|| self.draw_list("fontsize", cx));
        let style_panel = (self.open_list == Some("parastyle"))
            .then(|| self.draw_list("parastyle", cx));

        // 記号の一覧。**3つの一覧と同じ仕組み**(ui::picklist)で、マス目の並びで
        // 出します(2026-08-21。前は右上に固定の自前の格子でした)
        let (sym_win, symbol_panel) = self.symbol_panels(dk, cx);
        // **足したら、ここにも足す。** 開くだけ足して描く側を忘れると、
        // 一覧は開いているのに画面に何も出ません(2026-08-25 に実機で
        // 見つけました — 押してもマス目が出ませんでした)
        // 一覧の仕事(作る・名前を変える・消す)の欄(2026-08-26)
        let fl_panel = self.fl_panel();

        // 表の大きさ。**選ぶのではなく打ちます**(2026-08-25 発注者)
        let tbl_panel = self.tbl_panel(cx);
        let date_panel = (self.open_list == Some("datetime"))
            .then(|| self.draw_list("datetime", cx));
        let export_panel = (self.open_list == Some("f-export"))
            .then(|| self.draw_list("f-export", cx));
        // 揃え方と保護の種類の一覧も、この置き場で描く(中身は keys.rs)
        let user_font_panel = self.user_font_panel(cx);

        // 校正の指摘
        let proof_panel = self.proof_panel(cx);

        Panels {
            find_panel, cmt_panel, wm_panel, bm_panel, style_new_panel, hist_panel,
            chat_panel, pw_panel, url_panel, fm_panel, nav_panel, rp_panel,
            lk_panel, sd_panel, rb_panel, eq_panel, xr_panel,
            font_panel, size_panel, style_panel, symbol_panel, sym_win, proof_panel,
            tbl_panel, date_panel, export_panel, fl_panel, user_font_panel,
        }
    }

    /// **一覧の中身**(鍵, 見出し)。鍵で引き当て、見出しを画面に出します。
    pub(crate) fn list_items(&self, kind: &str) -> Vec<(String, String)> {
        match kind {
            // The quick symbols of the Insert symbol menu: the key is the number of the cell,
            // and "more" opens the Symbol window
            "inssymbol" => self
                .sym_quick
                .iter()
                .enumerate()
                .map(|(i, r)| (i.to_string(), char::from_u32(r.code).map(String::from).unwrap_or_default()))
                .chain(std::iter::once(("more".to_string(), ui::t!("more_symbols").to_string())))
                .collect(),
            // **書き出す形。** 文章の節から出せるのは5つです
            // (手引き `docs/ja/commands/ファイル/名前を付けてダウンロード.adoc` の表)。
            // `.adoc` はここに出しません — *保存の側*だからです
            "f-export" => vec![
                ("docx".into(), ui::t!("word_document_docx").to_string()),
                ("dotx".into(), "DOTX".to_string()),
                ("ott".into(), "OTT".to_string()),
                ("html".into(), ui::t!("web_page_html").to_string()),
                ("pdf".into(), ui::t!("pdf_pdf").to_string()),
                // Euro-Office's "Download as" has MD before RTF and TXT
                ("md".into(), ui::t!("markdown_md").to_string()),
                ("text".into(), ui::t!("plain_text_txt").to_string()),
            ],
            // 日付の形。**西暦と和暦**(鍵=出す字そのもの — 訳しません)
            "datetime" => crate::cmds::date_shape(),
            k if k.starts_with("sp-") => self.extra_list_items(k),
            "img-align" | "img-wrapping" | "prot-doc" | "pagebreak" | "hf-menu" | "insimage" | "pagenum" | "add-text" | "pagemargins" | "pageorient" | "pagesize" | "columns"
            | "hyphenation" | "line-numbers" | "insshape" | "insshape-2" | "toc"
            | "review-accept" | "review-reject" | "review-view" | "casemenu" => self.extra_list_items(kind),
            // **この機械の標準の書体**(2026-08-26)。中身は書体の一覧と同じ
            "user-font" => self.list_items("fontname"),
            "fontname" => {
                // **数で切りません**(2026-08-20)。前は先頭 24 件で切っていて、
                // 25 件目からは選べませんでした。代わりに絞り込みを付けます
                let q = self.font_filter.as_ref().map(|e| e.text().to_string()).unwrap_or_default();
                // **画面の言語の字が組める書体だけ**(2026-08-26)。前は
                // 日本語で決め打っていたので、韓国語の画面ではハングルの
                // 出ない書体ばかりが並んでいました
                let script = typeset::font::script_of(ui::language());
                typeset::font::list()
                    .iter()
                    // The list of the screen language's script is shortened to it, but a name that
                    // is typed searches every installed font ("carlito" has no kana)
                    .filter(|f| (q.is_empty() && f.covers(script) || !q.is_empty()) && f.regular)
                    .map(|f| f.name.clone())
                    .filter(|n| q.is_empty() || n.to_lowercase().contains(&q.to_lowercase()))
                    .map(|n| (n.clone(), n))
                    .collect()
            }
            "fontsize" => {
                // 並びは共通の表+この文書の標準(テンプレートの大きさ。既定 10.5)。
                // 前は writer 独自の12個で、+/−(共通の表を辿る)と食い違って
                // いました — 一覧で 10.5 を選べるのに + を押すと 11 に飛びました
                let std = self.doc.size_pt.unwrap_or(typeset::DEFAULT_PT);
                ui::combo::sizes_with(Some(std))
                    .into_iter()
                    .map(|pt| (pt.to_string(), ui::combo::size_label(pt)))
                    .collect()
            }
            // 照合は番号(`set_para_style`)。見出しは訳してよい字です
            _ => (0u8..=5)
                .map(|n| {
                    let label = match n {
                        0 => ui::t!("normal"),
                        1 => ui::t!("heading_1"),
                        2 => ui::t!("heading_2"),
                        3 => ui::t!("heading_3"),
                        4 => ui::t!("heading_4"),
                        _ => ui::t!("heading_5"),
                    };
                    (n.to_string(), label.to_string())
                })
                .collect(),
        }
    }

    /// Euro-Office's table menu: a grid of 10 columns and 8 rows (the cell under the pointer and
    /// the cells above and left of it are lit, the caption says rows x columns), and the entry
    /// for the size dialog
    pub(crate) fn table_picker(&self, cx: &mut gpui::Context<Self>) -> gpui::Div {
        let us = self.ui_scale;
        let c = ui::theme::chrome(ui::theme::is_dark(), ui::theme::App::Doc);
        let (bx, by, _bw, bh) = self.btn_box.borrow().get("instable").copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let (hr, hc) = self.tbl_hover;
        let cell = us * 18.0;
        let mut grid = div().flex().flex_col().gap(px(us * 2.0));
        for r in 0..8usize {
            let mut row = div().flex().flex_row().gap(px(us * 2.0));
            for k in 0..10usize {
                let lit = r < hr && k < hc;
                // Euro-Office's DimensionPicker draws on a canvas: --canvas-high-contrast
                // outlines (black, drawn half-covering a pixel so about #7f7f7f on screen),
                // --background-normal fill; lit cells use --background-accent-button with
                // --border-preview-hover.
                let dark = ui::theme::is_dark();
                let rgb = |v: u32| gpui::rgb(v);
                let (edge, edge_lit, fill, fill_lit) = if dark {
                    (rgb(0x999999), rgb(0x757575), rgb(0x333333), rgb(0x486f9e))
                } else {
                    (rgb(0x7f7f7f), rgb(0xcfcfcf), rgb(0xffffff), rgb(0x446995))
                };
                row = row.child(
                    div().id(SharedString::from(format!("tblcell-{r}-{k}")))
                        .w(px(cell)).h(px(cell)).flex_none()
                        .border_1().border_color(if lit { edge_lit } else { edge })
                        .bg(if lit { fill_lit } else { fill })
                        .on_mouse_move(cx.listener(move |t, _, _, cx| {
                            if t.tbl_hover != (r + 1, k + 1) {
                                t.tbl_hover = (r + 1, k + 1);
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
                            cx.stop_propagation();
                            t.open_list = None;
                            t.table_size = (r + 1, k + 1);
                            t.tbl_hover = (0, 0);
                            t.run_cmd("instable-go", cx);
                            cx.notify();
                        })),
                );
            }
            grid = grid.child(row);
        }
        let caption = if hr > 0 { format!("{} x {}", hc, hr) } else { "0 x 0".to_string() };
        div().absolute().left(px(us * bx)).top(px(us * (by + bh + 2.0)))
            .p(px(us * 8.0)).flex().flex_col().gap(px(us * 6.0))
            .rounded(px(us * 8.0)).bg(c.toolbar).border_1().border_color(c.border).shadow_md()
            .text_size(px(us * 12.0)).text_color(c.text)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex().justify_center().child(caption))
            .child(grid)
            .child(div().id("tbl-custom").h(px(us * 26.0)).flex().items_center().px(px(us * 4.0)).cursor_pointer()
                .hover(move |s| s.bg(c.hover))
                .child(SharedString::from(ui::t!("tb_tbl_custom").to_string()))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|t, _, _, cx| {
                    cx.stop_propagation();
                    t.open_list = None;
                    t.tbl_hover = (0, 0);
                    t.run_cmd("instable", cx);
                    cx.notify();
                })))
    }

    /// **一覧を描く**(手順2)。位置は押したボタンの真下です。
    pub(crate) fn draw_list(
        &self,
        kind: &'static str,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        if kind == "pagebreak" {
            return self.pagebreak_menu(cx);
        }
        if matches!(kind, "insshape" | "insshape-2") {
            return self.shape_gallery_panel(cx);
        }
        if matches!(kind, "sp-markers" | "sp-numbering" | "sp-multilevels") {
            return self.list_gallery_panel(kind, cx);
        }
        if kind == "toc" {
            return self.toc_gallery_panel(cx);
        }
        if kind == "sp-highlight" {
            return self.highlight_palette(cx);
        }
        if matches!(kind, "sp-fontcolor" | "sp-paracolor" | "sp-pagecolor" | "sp-bdcolour") {
            return self.colour_palette(kind, cx);
        }
        let us = self.ui_scale;
        let mut items = self.list_items(kind);
        // Euro-Office's size and margins lists: two- and three-line rows, a check mark on the
        // current value and a separator above the "custom" entry
        let (checked, separators) = self.layout_list_marks(kind, &mut items);
        // ボタンの箱は窓の座標で控えてあります(`btn_box`)。まだ描いて
        // いなければ左上へ逃がします — 黙って消えるよりは出すほうがよい
        // 2段目の一覧(`-2`)は、1段目と同じボタンの下に重ねます
        let btn = if kind == "casemenu" { "changecase" } else { kind.trim_end_matches("-2") };
        let btn = btn.strip_prefix("sp-").unwrap_or(btn);
        // The lists under the Borders list stand under the same button
        let btn = if matches!(btn, "bdwidth" | "bdcolour") { "borders" } else { btn };
        let (bx, by, bw, bh) = self.btn_box.borrow().get(btn).copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let want_h = items.iter().map(|(_, l)| if kind == "fontname" { 28.0 } else { 26.0 } + 14.0 * l.matches('\n').count() as f32).sum::<f32>()
            + if kind == "fontname" { 40.0 } else { 0.0 } + 12.0;
        let (up, at, max_h) = ui::combo::pop_place(by, by + bh, want_h, self.room().1);
        let x = ui::combo::pop_x(bx, self.room().0);
        let widths = match kind {
            "fontname" => ui::picklist::Width::Range(200.0, ui::combo::POP_W),
            "fontsize" => ui::picklist::Width::Range(bw.max(48.0), 96.0),
            "pagemargins" => ui::picklist::Width::Range(bw.max(160.0), 400.0),
            _ => ui::picklist::Width::Range(bw.max(160.0), 240.0),
        };
        // The font name list has no filter box: what is typed shows in the ribbon box
        let filter: Option<(String, bool)> = None;
        let draw_with_font = kind == "fontname";
        let (checked, separators): (Vec<&str>, Vec<&str>) = (checked.iter().map(|k| k.as_str()).collect(), separators.iter().map(|k| k.as_str()).collect());
        // Euro-Office's border list: "Border Style" and "Border Color" open a sub menu (an arrow at
        // the right), and "Inside" and "Inside Vertical" are greyed outside a table
        // (Toolbar.js: brdInner and brdInnerVert are disabled when the caret is not in a table)
        let borders = kind == "sp-borders";
        let arrows: Vec<&str> = if borders { vec!["style", "color"] } else { Vec::new() };
        let disabled: Vec<&str> = if borders && self.cursor_table().is_none() { vec!["inner", "innerv"] } else { Vec::new() };
        ui::picklist::panel_marks_scroll(
            &ui::picklist::Look {
                bg: crate::dk::lc(0xFFFFFF),
                border: crate::dk::lc(0xC6CDD3),
                fg: crate::dk::lc(0x1B1B1B),
                dim: crate::dk::lc(0x66707A),
                ghost: crate::dk::lc(0x9AA3AB),
                hover: crate::dk::lc(0xEAF2F7),
                accent: crate::dk::lc(0x165E83),
                // **文章の画面は倍率を掛けません**(2026-08-20 発注者。
                // 画面の文字の大きさは基本的に変えない決め)
                scale: us,
            },
            Some(&ui::picklist::Place {
                x,
                at,
                up,
                max_h,
                width: widths,
                grid: None,
            }),
            // **何に掛かるかを頭に出します。** 前の版が出していた案内で、
            // 「選んだ所だけ」なのか「段落ぜんぶ」なのかは、押す前に
            // 分かっていないと困ります
            match kind {
                "parastyle" => Some(ui::t!("paragraph_style_applies_selected").into()),
                // 分類の一覧には題を、形の一覧には選んだ分類の名前を出します
                "insshape" => Some(ui::t!("shape_category").into()),
                "insshape-2" => Some(crate::keys::shape_cat_label(self.list_cat).into()),
                _ => None,
            },
            filter,
            &items,
            // A list opened with the mouse highlights no row until the pointer or the arrow
            // keys choose one (Euro-Office); the font lists open on the current row
            if self.pick_kbd || (matches!(kind, "fontname" | "fontsize") && self.current_row_exists(kind)) { self.pick_sel } else { usize::MAX },
            move |key: &str| ui::picklist::Deco {
                swatch: if kind == "sp-fontcolor" || kind == "sp-highlight" || kind == "sp-paracolor" {
                    Some(u32::from_str_radix(key, 16).ok().map(|_| key.to_string()))
                } else {
                    None
                },
                // A name the font could not draw (a symbol font) stays in the UI font, as Euro-Office
                // draws the names it cannot render in its default face
                font: draw_with_font.then(|| if font_draws_its_name(key) { key.to_string() } else { String::new() }),
            },
            &arrows,
            move |key: &str| {
                // Euro-Office's small picture of each way the text goes round a drawing
                if kind == "img-wrapping" {
                    return Some(match key {
                        "inline" => "wrap-inline",
                        "square" => "wrap-square",
                        "tight" => "wrap-tight",
                        "through" => "wrap-through",
                        "topbottom" => "wrap-topbottom",
                        "infront" => "wrap-infront",
                        "behind" => "wrap-behind",
                        _ => return None,
                    });
                }
                if kind != "sp-borders" {
                    return None;
                }
                // (the list has no icon at "Border Style" and "Border Color")
                // Euro-Office's icon of each side or set of sides
                Some(match key {
                    "bottom" => "border-bottom",
                    "top" => "border-top",
                    "left" => "border-left",
                    "right" => "border-right",
                    "none" => "border-no",
                    "all" => "border-all",
                    "outer" => "border-out",
                    "inner" => "border-inside",
                    "innerv" => "border-insidevert",
                    "between" => "border-insidehor",
                    _ => return None,
                })
            },
            &checked,
            &separators,
            &disabled,
            &self.list_scroll,
            cx,
            move |this: &mut Writer, key, cx| this.choose_list(kind, key, cx),
        )
    }

    /// 一覧の項を選んだ。**閉じるのもここ**です。
    /// An event of the user: one step of undo of its own (the flag that says "this step took its
    /// checkpoint" is down before and after it, as `run_cmd` does)
    pub(crate) fn choose_list(&mut self, kind: &str, key: &str, cx: &mut gpui::Context<Self>) {
        // The greyed rows of the border list do nothing (also with the keyboard)
        if kind == "sp-borders" && matches!(key, "inner" | "innerv") && self.cursor_table().is_none() {
            return;
        }
        self.acted = false;
        self.choose_list_inner(kind, key, cx);
        self.acted = false;
    }

    fn choose_list_inner(&mut self, kind: &str, key: &str, cx: &mut gpui::Context<Self>) {
        self.open_list = None;
        self.font_filter = None;
        self.pick_sel = 0;
        match kind {
            "inssymbol" => {
                if key == "more" {
                    self.open_symbol_window();
                } else if let Some(r) = key.parse::<usize>().ok().and_then(|i| self.sym_quick.get(i)).cloned() {
                    self.symbol_insert(r.code, &r.font, true);
                }
            }
            "f-export" => match key {
                "docx" => self.export_as(cx, "docx"),
                "dotx" => self.export_as(cx, "dotx"),
                "ott" => self.export_as(cx, "ott"),
                "html" => self.save_html(cx),
                "pdf" => self.save_pdf(cx),
                "md" => self.export_as(cx, "md"),
                _ => self.export_as(cx, "txt"),
            },
            // **この機械の標準の書体を決める**(2026-08-26 発注者
            // 「ユーザーとしての標準設定は、HOME/~.config/ ディレクトリにおく」)
            "user-font" => self.set_user_font(key),
            k if k.starts_with("sp-") => self.choose_split_list(k, key),
            "toc" => self.choose_toc(key),
            "img-align" | "img-wrapping" | "prot-doc" | "pagebreak" | "casemenu" | "hf-menu" | "insimage" | "pagenum" | "add-text" | "pagemargins" | "pageorient" | "pagesize" | "columns"
            | "hyphenation" | "line-numbers" | "review-accept" | "review-reject" | "review-view" => self.choose_extra_list(kind, key, cx),
            "insshape" | "insshape-2" => {
                self.choose_shape_list(kind, key, cx)
            }
            "datetime" => {
                self.checkpoint(false); // 日付
                if self.hf_edit.is_some() {
                    self.hf_ed.insert(key);
                } else {
                    self.ed.insert(key);
                }
                self.on_edited();
                self.status =
                    ui::tf!("date_inserted_fixed_text", key).into();
            }
            "fontname" => {
                self.acted = false;
                let name = key.to_string();
                self.fmt_apply(&|r: &mut typeset::Run| r.font = Some(name.clone()));
                self.status = ui::tf!("font", key).into();
            }
            "fontsize" => {
                let Ok(pt) = key.parse::<f32>() else { return };
                self.acted = false;
                self.fmt_apply(&|r: &mut typeset::Run| r.size_pt = Some(pt.clamp(4.0, 400.0)));
                self.status = ui::tf!("size_pt", pt).into();
            }
            _ => {
                if let Ok(n) = key.parse::<u8>() {
                    self.set_para_style(n);
                }
            }
        }
        cx.notify();
    }

    /// 一覧の件数(↑↓ の端を決めるのに使います)。
    pub(crate) fn n_items(&self, kind: &str) -> usize {
        self.list_items(kind).len()
    }

    /// **Enter で今選んでいる項に決める**(手順2)。決めたら真。
    pub(crate) fn decide_list(&mut self, cx: &mut gpui::Context<Self>) -> bool {
        // **記号は Enter で決めません**(続けて何個も入れる形なので)
        let kind = match self.open_list {
            Some(k) if k != "inssymbol" => k,
            _ => return false,
        };
        // The size box: Enter applies what was typed (Euro-Office: 1 to 300, in steps of 0.5)
        if kind == "fontsize" {
            let typed = self.font_filter.as_ref().map(|e| e.text().trim().to_string()).unwrap_or_default();
            if !typed.is_empty() {
                match parse_font_size(&typed) {
                    Some(pt) => self.choose_list("fontsize", &pt.to_string(), cx),
                    None => {
                        // The box goes back to the size of the selection and stays open
                        self.font_filter = Some(Editor::new(""));
                        self.status = ui::tf!("not_number", typed).into();
                    }
                }
                return true;
            }
        }
        // A font name that was typed: Enter takes the name that is typed, or else the first of the
        // names that contain it (no arrow key is needed)
        if kind == "fontname" && !self.pick_kbd {
            let typed = self.font_filter.as_ref().map(|e| e.text().trim().to_lowercase()).unwrap_or_default();
            if !typed.is_empty() {
                let items = self.list_items(kind);
                let at = items.iter().position(|(k, _)| k.to_lowercase() == typed).or(if items.is_empty() { None } else { Some(0) });
                match at {
                    Some(i) => {
                        let key = items[i].0.clone();
                        self.choose_list(kind, &key, cx);
                    }
                    None => self.status = ui::t!("there_no_font_name").into(),
                }
                return true;
            }
        }
        if !self.pick_kbd && !(matches!(kind, "fontname" | "fontsize") && self.current_row_exists(kind)) {
            // No row is highlighted, so Enter has nothing to choose; Euro-Office closes the list
            self.open_list = None;
            self.font_filter = None;
            self.pick_sel = 0;
            return true;
        }
        let items = self.list_items(kind);
        match items.get(self.pick_sel) {
            Some((key, _)) => {
                let key = key.clone();
                self.choose_list(kind, &key, cx);
            }
            // 絞り込んで1つも残らなかったとき。**黙って閉じません** —
            // 打った字が悪いのか、そういう書体が無いのかが分かるように
            None => {
                self.status = ui::t!("there_no_font_name").into();
            }
        }
        true
    }
}

/// Whether the font with this family name can draw its own name: a name with Latin letters needs
/// Latin letters in the font (a symbol font would show boxes)
fn font_draws_its_name(name: &str) -> bool {
    if !name.chars().any(|c| c.is_ascii_alphabetic()) {
        return true;
    }
    typeset::font::list().iter().find(|f| f.name == name).is_none_or(|f| f.latin)
}

/// The value of the font size box as Euro-Office reads it: digits with one optional point or
/// comma and an optional plus sign; below 1 gives 1, above 300 gives 300, and the value goes to
/// the nearest half point (`Math.floor((v + 0.4) * 2) / 2`). `None` for anything else
pub(crate) fn parse_font_size(text: &str) -> Option<f32> {
    let t = text.trim();
    let t = t.strip_prefix('+').unwrap_or(t);
    let mut seps = 0;
    let mut digits = 0;
    for c in t.chars() {
        match c {
            '0'..='9' => digits += 1,
            '.' | ',' => seps += 1,
            _ => return None,
        }
    }
    if digits == 0 || seps > 1 {
        return None;
    }
    let v: f32 = t.replace(',', ".").parse().ok()?;
    let v = v.clamp(1.0, 300.0);
    Some(((v + 0.4) * 2.0).floor() / 2.0)
}

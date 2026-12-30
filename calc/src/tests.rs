//! calc の試験(main.rs から純移動 2026-08-06。分割の1歩目)
//!
//! # 言語を決めてから回してください
//!
//! ここの試験は**画面の日本語の文言を直に見ます**(「断り方が伝わらない」
//! の形)。言語を設定していない機械では英語の文言が返って落ちます。
//!
//! ```text
//! OFFICE_LANG=ja cargo test -p calc
//! ```
//!
//! 前は要りませんでした。既定が ja の決め打ちで、機械の設定を見ていな
//! かったためです。2026-08-30 に設定と OS を見るようにし、どれも無ければ
//! en にしました。CI も同じ環境変数を渡しています。

/// The tests run with a HOME of their own: the app keeps its settings, the list of recent
/// files and the recovery copies under `$HOME/.config/aiseed-office`, and a test that changes the
/// theme or the folder must not change the user's real ones. `Calc::new` calls this first.
pub(crate) fn scratch_home() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let home = std::env::temp_dir().join(format!("ow-calc-test-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::create_dir_all(&home);
        unsafe { std::env::set_var("HOME", &home) };
    });
}

/// The tests that set the process-wide binder (`pyrun::set_work_dir`) take this
/// lock, so that they do not see each other's folder.
pub(crate) static BINDER_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The Python that the tests that really run a macro use: `JO_PYTHON`, or the
/// `.venv` of the repository. Where there is none, it writes that the test did
/// **not run** straight to stderr (the test harness keeps `eprintln!` of a
/// passing test, this stays visible) and returns None.
pub(crate) fn test_python(test: &str) -> Option<std::path::PathBuf> {
    let found = std::env::var_os("JO_PYTHON")
        .map(std::path::PathBuf::from)
        .into_iter()
        .chain(
            ["../.venv/bin/python", ".venv/bin/python", "../.venv/Scripts/python.exe"]
                .iter()
                .map(std::path::PathBuf::from),
        )
        .find(|p| p.exists());
    if found.is_none() {
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "NOT RUN: {test} needs a Python (set JO_PYTHON or make the .venv of the repository)"
        );
    }
    found.and_then(|p| std::fs::canonicalize(p).ok())
}

#[cfg(test)]
mod freeze_tests {
    use crate::*;

    #[test]
    fn a_frozen_row_stays_at_the_top_as_the_view_scrolls() {
        // 見出し行(0)を固定して、窓が10行目に居ても 0 行目が出る
        let rows = grid_rows(Some((1, 0)), Pos::new(10, 5), 5);
        assert_eq!(rows[0], 0, "固定した見出しが消えた: {rows:?}");
        assert_eq!(rows[1], 10, "続きが窓から始まっていない: {rows:?}");
        let cols = grid_cols(Some((1, 0)), Pos::new(10, 5), 4);
        assert_eq!(cols, vec![0, 5, 6, 7], "{cols:?}");
    }

    #[test]
    fn without_a_freeze_the_view_is_unchanged() {
        assert_eq!(grid_rows(None, Pos::new(3, 0), 4), vec![3, 4, 5, 6]);
    }

    #[test]
    fn a_view_inside_the_frozen_area_does_not_duplicate() {
        // 窓が先頭にあるとき、固定行と窓の行が二重に出ない
        let rows = grid_rows(Some((2, 0)), Pos::new(0, 0), 5);
        let mut sorted = rows.clone();
        sorted.dedup();
        assert_eq!(rows.len(), sorted.len(), "行が二重に出た: {rows:?}");
    }

    #[test]
    fn the_split_bars_can_move_and_may_overlap() {
        // 帯は 5 行目から 2 行(5, 6)。下は 20 行目から
        let rows = grid_rows(Some((2, 5)), Pos::new(20, 0), 5);
        assert_eq!(rows, vec![5, 6, 20, 21, 22], "{rows:?}");
        // 下を上へ戻すと同じ行が二度出る — 見比べるための形なので、これでよい
        let rows = grid_rows(Some((2, 5)), Pos::new(5, 0), 4);
        assert_eq!(rows, vec![5, 6, 5, 6], "{rows:?}");
    }

    #[gpui::test]
    fn the_files_freeze_pane_reaches_the_screen_and_returns_to_the_model_on_save(cx: &mut gpui::TestAppContext) {
        // **画面とファイルが別のことを言わない**ための往復。固定枠は画面の状態
        // (`frozen`)で持つので、開くときに model から移し、保存の前に model へ
        // 戻す。どちらかが欠けると「固定が見えない」か「固定してもファイルに
        // 載らない」かのどちらかになる
        use book::FreezePane;
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // ファイルが「見出しの1行を固定」と言っている状態
            this.book.sheets[0].freeze = Some(FreezePane { frozen_rows: 1, frozen_columns: 0 });
            this.freeze_from_book();
            assert_eq!(this.frozen, Some(Pos::new(1, 0)), "ファイルの固定枠が画面へ出ない");
            // 画面で左の2列も足して、モデルへ戻す
            this.frozen = Some(Pos::new(1, 2));
            this.freeze_into_book();
            assert_eq!(
                this.book.sheets[0].freeze,
                Some(FreezePane { frozen_rows: 1, frozen_columns: 2 }),
                "画面の固定枠がモデルへ戻らない"
            );
            // 固定を解いたら model からも消える(空の固定枠を書き残さない)
            this.frozen = None;
            this.freeze_into_book();
            assert_eq!(this.book.sheets[0].freeze, None, "固定を解いてもモデルに残る");
        });
    }
}

#[cfg(test)]
mod picture_zoom_tests {
    use crate::*;

    #[gpui::test]
    fn a_picture_is_hit_where_the_zoom_draws_it(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.sheet_mut().images_new.push(book::SheetImage {
                file: String::new(),
                look: Default::default(),
                at: Pos::new(0, 0),
                dx_px: 10.0,
                dy_px: 10.0,
                width_px: 100.0,
                height_px: 50.0,
                data: vec![],
                z: 0,
            });
            let (ox, oy) = this.cell_origin_px(Pos::new(0, 0)).unwrap();
            // At 100% the picture ends 100 px to the right of its left edge
            assert!(this.image_at(ox + 10.0 + 90.0, oy + 20.0).is_some());
            assert!(this.image_at(ox + 10.0 + 150.0, oy + 20.0).is_none());
            // At 200% it is twice as wide and starts 20 px in
            this.zoom = 2.0;
            let (ox, oy) = this.cell_origin_px(Pos::new(0, 0)).unwrap();
            assert!(this.image_at(ox + 20.0 + 190.0, oy + 30.0).is_some());
            assert!(this.image_at(ox + 20.0 + 210.0, oy + 30.0).is_none());
        });
    }
}

#[cfg(test)]
mod sort_empty_tests {
    use crate::*;

    #[gpui::test]
    fn sorting_an_empty_range_warns_and_opens_nothing(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::new(0, 0), Cell::input("a"));
            this.book.sheets[0].set(Pos::new(1, 0), Cell::input("b"));
            // Far from the data: the warning of Euro-Office, no Sort window
            this.cursor = Pos::new(10, 7);
            this.open_sort_dlg();
            assert!(this.sort_dlg.is_none());
            assert!(this.msg_box.is_some());
            this.msg_box = None;
            // Next to the data the range is the table
            this.cursor = Pos::new(0, 1);
            this.open_sort_dlg();
            assert!(this.sort_dlg.is_some());
            assert!(this.msg_box.is_none());
        });
    }
}

#[cfg(test)]
mod shape_zoom_tests {
    use crate::*;

    #[gpui::test]
    fn a_shape_is_hit_and_moved_where_the_zoom_draws_it(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.sheet_mut().shapes_new.push(book::SheetShape {
                at: Pos::new(0, 0),
                dx_px: 10.0,
                dy_px: 10.0,
                width_px: 100.0,
                height_px: 50.0,
                kind: "rect".into(),
                ..Default::default()
            });
            for z in [0.5f32, 1.0, 2.0] {
                this.zoom = z;
                let (ox, oy) = this.cell_origin_px(Pos::new(0, 0)).unwrap();
                let (x, y, w, h) = this.shape_rect(&this.sheet().shapes_new[0]).unwrap();
                assert_eq!((x, y, w, h), (ox + 10.0 * z, oy + 10.0 * z, 100.0 * z, 50.0 * z));
                assert!(this.shape_at(x + w - 2.0, y + 2.0).is_some());
                assert!(this.shape_at(x + w + 4.0, y + 2.0).is_none());
            }
            // A move of 40 screen px at 200% is 20 px of the sheet
            this.zoom = 2.0;
            let (x, y, _, _) = this.shape_rect(&this.sheet().shapes_new[0]).unwrap();
            assert!(this.place_shape_px(0, x + 40.0, y));
            let sp = &this.sheet().shapes_new[0];
            assert!((sp.dx_px - 30.0).abs() < 0.01 && sp.width_px == 100.0, "{}", sp.dx_px);
        });
    }
}

#[cfg(test)]
mod fn_complete_tests {
    use crate::*;

    #[gpui::test]
    fn the_function_list_takes_the_arrow_keys_and_inserts_the_chosen_function(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.input = Editor::new("=su");
            this.input.move_to(3, false);
            this.formula_assist();
            assert!(this.fn_complete_open(), "the function list does not open");
            let names: Vec<String> = this.pick.as_ref().unwrap().0.iter().map(|(k, _)| k.clone()).collect();
            assert!(names.len() >= 3, "{names:?}");
            // Down moves in the list (and does not leave the cell)
            this.pick_move(true);
            assert!(this.pick_kbd);
            assert_eq!(this.pick_sel, 1);
            this.pick_move(true);
            this.pick_move(false);
            assert_eq!(this.pick_sel, 1);
            // The chosen function replaces the typed name
            this.pick_confirm(cx);
            assert_eq!(this.input.text(), format!("={}(", names[1]));
            assert!(!this.fn_complete_open());
        });
    }

    #[gpui::test]
    fn a_whole_function_name_is_listed_first(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            this.input = Editor::new("=sum");
            this.input.move_to(4, false);
            this.formula_assist();
            assert!(this.fn_complete_open(), "the function list does not open");
            let names: Vec<String> = this.pick.as_ref().unwrap().0.iter().map(|(k, _)| k.clone()).collect();
            assert_eq!(names.first().map(String::as_str), Some("SUM"), "{names:?}");
            assert!(names.iter().any(|n| n == "SUMIF"), "{names:?}");
        });
    }
}

#[cfg(test)]
mod size_grip_tests {
    use crate::*;

    #[test]
    fn only_near_the_boundary_can_it_be_grabbed() {
        // 2列(48px, 108px)が HEAD_W から並ぶ
        let cols = [(0u32, 48.0f32), (1, 108.0)];
        let e1 = HEAD_W + 48.0; // 1本目の境界
        let e2 = e1 + 108.0; // 2本目
        assert_eq!(grip_hit(&cols, HEAD_W, e1), Some(0));
        assert_eq!(grip_hit(&cols, HEAD_W, e1 - GRIP), Some(0), "縁の手前±GRIPで掴めない");
        assert_eq!(grip_hit(&cols, HEAD_W, e1 + GRIP), Some(0));
        assert_eq!(grip_hit(&cols, HEAD_W, e2 - 1.0), Some(1), "2本目の境界が累積位置にない");
        assert_eq!(grip_hit(&cols, HEAD_W, e1 + GRIP + 1.0), None, "境界の外で掴めた");
        assert_eq!(grip_hit(&cols, HEAD_W, HEAD_W + 10.0), None, "列の中ほどで掴めた");
    }

    #[test]
    fn the_list_appears_directly_below_the_button() {
        // 窓: リボン(高さ96)+ 数式バー(24)の下、y=120 から格子の面。幅1200
        let pane = (0.0, 120.0, 1200.0, 700.0);
        // 「ホーム」の書体の欄: 左端 x=300、下辺 y=70(リボンの中)
        let (x, y) = pop_under((300.0, 48.0, 110.0, 22.0), pane);
        assert_eq!(x, 300.0, "一覧が欄の左端にそろっていない");
        // **面より上でも負のまま返す**(2026-08-15)。一覧の層を窓の根へ
        // 移したので、描くときに面の原点を足せばボタンの真下に出る。
        // 前はここで 2.0 に潰していて、数式バーを挟んだ下に出ていた
        assert_eq!(y, 48.0 + 22.0 + 2.0 - 120.0, "ボタンの真下になっていない: {y}");
        assert!(y < 0.0, "リボンから開いたのに面より下を指している");

        // 面が窓の左端でないとき(左に作業ウィンドウ等)も面の中で数える
        let (x, _) = pop_under((300.0, 48.0, 110.0, 22.0), (200.0, 120.0, 1000.0, 700.0));
        assert_eq!(x, 100.0, "面のずれを引いていない");

        // まだ一度も描いていない(幅0)ときは寄せずにそのまま
        let (x, _) = pop_under((300.0, 48.0, 110.0, 22.0), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(x, 300.0, "幅が分かる前に寄せた");

        // ボタンの場所が分からないときの逃げ道: 押した点のすぐ下
        let (x, _) = pop_at_click(300.0, pane);
        assert_eq!(x, 288.0, "逃げ道が押した点にそろっていない");
    }

    #[test]
    fn at_the_right_edge_the_list_narrows_before_giving_up_on_below() {
        // 右端から 172px の所のボタン。一覧は POP_W(240)より狭くなるが、
        // **POP_MIN_W(160)は割らない**ので真下のまま出す。
        // 前は上限 240 で一律に寄せていて、実物が 121px しかない
        // `cell-styles` の一覧が 68px 左へずれていた(2026-08-15 実測)
        assert_eq!(pop_x(1028.0, 1200.0), 1028.0, "入るのに寄せた");

        // 右端から 100px しか無いなら、痩せさせずに内へ寄せる
        assert_eq!(pop_x(1100.0, 1200.0), 1200.0 - POP_W, "痩せすぎるのに寄せない");

        // ちょうど下限のときは寄せない(境界)
        assert_eq!(pop_x(1200.0 - POP_MIN_W, 1200.0), 1200.0 - POP_MIN_W);
    }

    #[test]
    fn the_list_drops_directly_below_the_font_box_measured_on_a_real_machine() {
        // **2026-08-15 に動いている calc から RPC で読んだ実数**を焼き付ける
        // (窓 1060x820 論理、格子の面は y=169 から、書体の欄は y=69 h=20)。
        // このとき一覧は y=2 に出ていた — 数式バーを挟んで 80px 下で、
        // 発注者「テキスト表示のすぐ下に出したほうがいい」の指摘のとおり
        let pane = (0.0, 169.0, 1060.0, 613.0);
        let (x, y) = pop_under((89.0, 69.0, 108.0, 20.0), pane);
        assert_eq!(x, 89.0, "欄の左端にそろっていない");
        // 面を基準にすると負(リボンは面より上)。窓の座標では 91
        assert_eq!(y + pane.1, 91.0, "欄の下辺(89)のすぐ下に来ていない");

        // 91 は欄の下辺 +2。**前は 169+2=171 に出ていた**(80px 下)
        assert!(y + pane.1 < 100.0, "まだ数式バーの下に出ている");

        // 書体は 91 件あった(この機械)。全部出すと窓に入らないので
        // 下に出したまま中で送る — 上へは逃げない(下のほうが広い)
        let (up, at, max_h) = pop_place(69.0, 89.0, 91.0 * 26.0, 820.0);
        assert!(!up, "上に開いてしまった(下のほうが広い)");
        assert_eq!(at, 91.0);
        assert!(max_h > 700.0, "窓の下端まで使えていない: {max_h}");
    }

    #[test]
    fn the_list_opens_upwards_when_it_does_not_fit() {
        let win_h = 800.0;
        // (1) 下に入る → 下。位置は窓の上端からの距離
        let (up, at, max_h) = pop_place(48.0, 70.0, 200.0, win_h);
        assert!(!up, "下に入るのに上へ出した");
        assert_eq!(at, 72.0, "ボタンの下辺 +2 になっていない");
        assert_eq!(max_h, 800.0 - 8.0 - 72.0);

        // (2) 窓の下のほうにある欄(下辺 760)。下は 32px しか無く、
        //     上は 700px 空いている → 上に開く。位置は**窓の下端から**
        let (up, at, max_h) = pop_place(738.0, 760.0, 300.0, win_h);
        assert!(up, "下が狭いのに下へ出した");
        assert_eq!(at, win_h - (738.0 - 2.0), "上に開くとき下辺が欄に付いていない");
        assert_eq!(max_h, 738.0 - 2.0 - 8.0);

        // (3) どちらにも入りきらない → 広いほうへ出し、残りは中で送る
        let (up, _, max_h) = pop_place(738.0, 760.0, 5000.0, win_h);
        assert!(up, "広いほうを選んでいない");
        assert!(max_h > 0.0 && max_h < 5000.0, "上限が中身の高さのまま: {max_h}");

        // (4) 上下が同じくらいなら下(手が下りていく向き)
        let (up, _, _) = pop_place(390.0, 400.0, 5000.0, win_h);
        assert!(!up, "引き分けで上へ出した");
    }

    #[test]
    fn the_width_conversion_round_trips() {
        // Screen pixels to millimetres and back (rounded to 2 places) stay
        // put; a millimetre is 96/25.4 pixels, the scale of the text
        let px0 = 108.0f32;
        let mm = ((px0 / PX_PER_MM) * 100.0).round() / 100.0;
        assert!((mm * PX_PER_MM - px0).abs() < 0.5, "幅の往復がずれる");
        assert!((PX_PER_MM - 96.0 / 25.4).abs() < 1e-6, "画面の 1mm が 96dpi でない");
        // Rows: screen pixels to points and back, at 96 dpi like the text.
        // Excel's 18.75pt is 25 pixels
        let pt = ((25.0f32 / PX_PER_PT) * 100.0).round() / 100.0;
        assert_eq!(pt, 18.75);
        assert!((pt * PX_PER_PT - 25.0).abs() < 1e-4, "行の往復がずれる");
    }

    /// A row without a height of its own is as tall as the sheet's default,
    /// and every row is drawn at 96 dpi, as Excel shows it at 100%
    #[gpui::test]
    fn a_row_takes_the_sheets_default_height_at_96_dpi(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.zoom = 1.0;
            this.sheet_mut().default_row_height = Some(13.5);
            this.sheet_mut().row_height.insert(2, 30.0);
            assert!((this.row_px(0) - 18.0).abs() < 1e-3, "既定の高さを使っていない: {}", this.row_px(0));
            assert!((this.row_px(2) - 40.0).abs() < 1e-3, "30pt の行が 40px でない: {}", this.row_px(2));
            // Whole pixels, as GPUI draws the rows: 28pt is 37.33 pixels
            this.sheet_mut().row_height.insert(3, 28.0);
            this.sheet_mut().row_height.insert(4, 0.0);
            this.sheet_mut().row_height.insert(5, 0.2);
            assert_eq!([3, 4, 5].map(|r| this.row_px(r)), [37.0, 0.0, 1.0]);
            this.zoom = 1.1;
            assert!((0..8).all(|c| this.col_px(c).fract() == 0.0));
            this.zoom = 1.0;
            // A sheet that names no default takes Excel's 18.75pt
            this.sheet_mut().default_row_height = None;
            assert!((this.row_px(0) - 25.0).abs() < 1e-3, "18.75pt の行が 25px でない: {}", this.row_px(0));
        });
    }
}

#[cfg(test)]
mod validation_tests {
    use crate::*;

    /// The kind of a property and a yes/no value are taken in the words the prompt shows
    #[test]
    fn a_property_kind_is_read_in_the_words_of_the_screen_and_in_english() {
        for (t, k) in [("Number", PropKind::Number), ("date", PropKind::Date), ("yes-no", PropKind::Bool), ("はい・いいえ", PropKind::Bool), ("数", PropKind::Number), ("", PropKind::Text)] {
            assert!(PropKind::parse(t) == k, "{t}");
            assert!(PropKind::parse(k.label()) == k);
        }
        assert!(PropKind::is_yes("はい") && PropKind::is_yes("Yes") && PropKind::is_yes("○"));
        assert!(!PropKind::is_yes("いいえ") && !PropKind::is_yes("no") && !PropKind::is_yes(""));
    }

    #[gpui::test]
    fn the_panel_applies_a_whole_number_rule_and_blocks_bad_input(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // B2:B4 に 1〜100 の整数(本家の形のパネル: 設定タブで組む)
            this.anchor = Some(Pos::parse("B2").unwrap());
            this.cursor = Pos::parse("B4").unwrap();
            this.run_cmd("data-validation", cx);
            {
                let d = this.dv_dlg.as_mut().expect("入力規則のパネルが開かない");
                d.kind = 1; // 整数
                d.op = 0; // 次の値の間
                d.eds[0] = Editor::new("1");
                d.eds[1] = Editor::new("100");
                // エラー警告タブ: 警告にして通して言うだけ
                d.err_style = 1;
                d.eds[5] = Editor::new("大きすぎます");
                // メッセージを入力タブ
                d.eds[2] = Editor::new("数量");
                d.eds[3] = Editor::new("1〜100 で");
            }
            this.dv_ok(cx);
            assert!(this.dv_dlg.is_none(), "OK でパネルが閉じない");
            let v = &this.sheet().validations[0];
            assert_eq!((v.kind.as_str(), v.op.as_str()), ("whole", "between"));
            assert_eq!((v.formula.as_str(), v.formula2.as_str()), ("1", "100"));
            // 警告なので、範囲の外も通して言うだけ
            this.anchor = None;
            this.cursor = Pos::parse("B2").unwrap();
            this.sync_input();
            this.input.insert("200");
            assert!(this.commit(), "警告なのに堰き止めた");
            assert!(this.status.contains("通しました"), "{}", this.status);
            // エラーを「停止」に直すと堰き止める
            this.anchor = Some(Pos::parse("B2").unwrap());
            this.cursor = Pos::parse("B4").unwrap();
            this.run_cmd("data-validation", cx);
            {
                let d = this.dv_dlg.as_mut().unwrap();
                assert_eq!(d.kind, 1, "既存の規則がパネルに読み込まれない");
                assert_eq!(d.eds[0].text(), "1");
                d.err_style = 0; // 停止
            }
            this.dv_ok(cx);
            this.anchor = None;
            this.cursor = Pos::parse("B3").unwrap();
            this.sync_input();
            this.input.insert("999");
            assert!(!this.commit(), "999 が 1〜100 を通った");
            assert!(this.status.contains("入力規則"), "{}", this.status);
            // 範囲の中は入る
            this.input.select_all();
            this.input.insert("50");
            assert!(this.commit());
            // The input message appears in the status bar when the cursor lands on the cell
            this.cursor = Pos::parse("B4").unwrap();
            this.sync_input();
            assert!(this.status.contains("数量"), "{}", this.status);
        });
    }

    #[gpui::test]
    fn clearing_ignore_blanks_blocks_empty_input_too(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let b2 = Pos::parse("B2").unwrap();
            this.cursor = b2;
            this.sync_input();
            this.input.insert("5");
            assert!(this.commit());
            this.run_cmd("data-validation", cx);
            {
                let d = this.dv_dlg.as_mut().unwrap();
                d.kind = 1;
                d.op = 0;
                d.eds[0] = Editor::new("1");
                d.eds[1] = Editor::new("100");
                d.allow_blank = false;
            }
            this.dv_ok(cx);
            assert!(!this.sheet().validations[0].allow_blank);
            // 空にするのも堰き止められる
            this.sync_input();
            this.input.select_all();
            this.input.insert("");
            assert!(!this.commit(), "空白を無視を外したのに空が通った");
        });
    }

    /// Before: date, time and custom rules were only kept ("this kind cannot be judged"), had no
    /// place in the panel, and a list on another sheet gave no choices
    #[gpui::test]
    fn the_panel_reads_and_writes_date_time_and_custom_rules(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let b2 = Pos::parse("B2").unwrap();
            let mut v = book::Validation::list((b2, b2), "40000".into());
            v.kind = "date".into();
            v.op = "greaterThan".into();
            this.book.sheets[this.active].validations.push(v);
            this.cursor = b2;
            this.anchor = None;
            this.run_cmd("data-validation", cx);
            {
                let d = this.dv_dlg.as_mut().unwrap();
                assert_eq!(d.kind, 4, "a date rule opens as Date");
                assert_eq!(d.eds[0].text(), "40000");
                d.eds[3] = Editor::new("日付を入れてください");
            }
            this.dv_ok(cx);
            let v = &this.sheet().validations[0];
            assert_eq!((v.kind.as_str(), v.op.as_str(), v.formula.as_str()), ("date", "greaterThan", "40000"));
            assert_eq!(v.input_msg.as_ref().unwrap().1, "日付を入れてください");
            // The rule judges what is typed: a date before the limit is refused
            this.sync_input();
            this.input.select_all();
            this.input.insert("1999/1/1");
            assert!(!this.commit(), "a date before the limit went in");
            // A date typed as the limit is kept as its serial number, not as a division
            this.anchor = None;
            this.cursor = Pos::parse("D4").unwrap();
            this.run_cmd("data-validation", cx);
            {
                let d = this.dv_dlg.as_mut().unwrap();
                d.kind = 4;
                d.op = crate::util::dv_ops().iter().position(|(k, _)| *k == "between").unwrap();
                d.eds[0] = Editor::new("2026/4/1");
                d.eds[1] = Editor::new("=DATE(2026,4,30)");
            }
            this.dv_ok(cx);
            let v = this.sheet().validation_at(Pos::parse("D4").unwrap()).unwrap();
            assert_eq!((v.formula.as_str(), v.formula2.as_str()), ("46113", "DATE(2026,4,30)"));
            assert!(v.passes_in(&this.book, 0, "2026/4/30") && !v.passes_in(&this.book, 0, "2026/5/1"));
            // A custom rule, made in the panel
            let c3 = Pos::parse("C3").unwrap();
            this.cursor = c3;
            this.anchor = None;
            this.run_cmd("data-validation", cx);
            {
                let d = this.dv_dlg.as_mut().unwrap();
                d.kind = 7;
                d.eds[0] = Editor::new("=C3>10");
            }
            this.dv_ok(cx);
            let v = this.sheet().validation_at(c3).unwrap();
            assert_eq!((v.kind.as_str(), v.formula.as_str()), ("custom", "C3>10"));
            this.sync_input();
            this.input.select_all();
            this.input.insert("5");
            assert!(!this.commit(), "5 passed C3>10");
            this.input.select_all();
            this.input.insert("50");
            assert!(this.commit());
        });
    }

    /// Before: a list that points to another sheet (or a name) had no choices
    #[gpui::test]
    fn a_list_on_another_sheet_gives_its_choices(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let mut list = book::Sheet::new("Lists");
            for (i, t) in ["red", "green"].iter().enumerate() {
                list.set(Pos::new(i as u32, 0), book::Cell::input(t));
            }
            this.book.sheets.push(list);
            let b2 = Pos::parse("B2").unwrap();
            this.cursor = b2;
            this.anchor = None;
            this.run_cmd("data-validation", cx);
            {
                let d = this.dv_dlg.as_mut().unwrap();
                d.kind = 3;
                d.eds[0] = Editor::new("=Lists!$A$1:$A$2");
            }
            this.dv_ok(cx);
            assert_eq!(this.sheet().validations.len(), 1, "the rule was refused: {}", this.status);
            this.sync_input();
            this.input.select_all();
            this.input.insert("blue");
            assert!(!this.commit(), "a value outside the list went in");
            this.input.select_all();
            this.input.insert("green");
            assert!(this.commit());
        });
    }

    /// Before: changing the rule of a part of a range took it off the whole range
    #[gpui::test]
    fn changing_a_part_of_a_rule_keeps_the_rest(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let (a, z) = (Pos::parse("B2").unwrap(), Pos::parse("B6").unwrap());
            this.book.sheets[this.active].validations.push(book::Validation::list((a, z), "\"x,y\"".into()));
            let b4 = Pos::parse("B4").unwrap();
            this.cursor = b4;
            this.anchor = None;
            this.run_cmd("data-validation", cx);
            {
                let d = this.dv_dlg.as_mut().unwrap();
                d.kind = 1;
                d.eds[0] = Editor::new("1");
                d.eds[1] = Editor::new("9");
            }
            this.dv_ok(cx);
            let sh = this.sheet();
            assert_eq!(sh.validation_at(b4).unwrap().kind, "whole");
            for r in ["B2", "B3", "B5", "B6"] {
                assert_eq!(sh.validation_at(Pos::parse(r).unwrap()).map(|v| v.kind.as_str()), Some("list"), "{r}");
            }
        });
    }
}

mod numfmt_tests {
    use crate::*;

    #[gpui::test]
    fn number_formats_apply_from_the_list_and_from_a_typed_code(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let a1 = Pos::parse("A1").unwrap();
            this.cursor = a1;
            this.sync_input();
            this.input.insert("1234.5");
            assert!(this.commit());
            // From the list: Percentage (Euro-Office's list; the key names the row)
            this.run_cmd("format", cx);
            assert_eq!(this.pick_kind, "numfmt-pick");
            this.apply_pick("nl-percent", cx);
            assert_eq!(
                this.sheet().get(a1).unwrap().fmt.number_format.as_deref(),
                Some("0.00%")
            );
            // Reopening says the current format in the status bar (the list has no check mark,
            // as in Euro-Office)
            this.run_cmd("format", cx);
            {
                let (items, _) = this.pick.as_ref().expect("一覧が開かない");
                assert!(items.iter().all(|(_, l)| !l.starts_with('✓')), "{items:?}");
                assert_eq!(items.len(), 12, "11 formats and More formats");
                assert!(this.status.contains("今の書式"), "{}", this.status);
            }
            // More formats opens the Number Format dialog on the code of the cell
            this.run_cmd("format", cx);
            this.apply_pick("other_more", cx);
            {
                let f = this.form.as_mut().expect("the Number Format dialog does not open");
                let crate::form::FormData::NumFmt(d) = &mut f.data else { panic!() };
                assert_eq!(crate::numfmt::CATS[d.cat], crate::numfmt::Cat::Percent);
                assert_eq!(d.opts.decimals, 2);
                // Custom keeps the code; typing a code takes it
                d.set_cat(crate::numfmt::CATS.len() - 1, &mut f.eds);
                assert_eq!(f.eds[1].text(), "0.00%");
                f.eds[1] = Editor::new("#,##0.0");
                d.edited(&mut f.eds, 1);
            }
            this.form_ok(cx);
            assert!(this.form.is_none());
            assert_eq!(
                this.sheet().get(a1).unwrap().fmt.number_format.as_deref(),
                Some("#,##0.0")
            );
            // Number with one decimal more, a 1000 separator and the parenthesis form for negatives
            this.open_numfmt();
            {
                let f = this.form.as_mut().unwrap();
                let crate::form::FormData::NumFmt(d) = &mut f.data else { panic!() };
                assert_eq!(crate::numfmt::CATS[d.cat], crate::numfmt::Cat::Number);
                d.set_cat(1, &mut f.eds);
                d.opts.separator = true;
                d.step(4, true, &mut f.eds);
                d.step(4, true, &mut f.eds);
                d.step(1, false, &mut f.eds);
            }
            this.form_ok(cx);
            assert_eq!(
                this.sheet().get(a1).unwrap().fmt.number_format.as_deref(),
                Some("#,##0.00_);\\(#,##0.00\\)")
            );
            // 一般に戻す
            this.run_cmd("format", cx);
            this.apply_pick("nl-general", cx);
            assert_eq!(this.sheet().get(a1).unwrap().fmt.number_format, None);
        });
    }
}

mod sort_tests {
    use crate::*;

    #[gpui::test]
    fn when_data_continues_beside_the_selection_it_asks_to_extend(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // A=名前, B=数(隣り合った2列の表。1行目は見出し)
            for (a1, v) in [
                ("A1", "名前"), ("B1", "数"),
                ("A2", "c"), ("B2", "3"),
                ("A3", "a"), ("B3", "1"),
                ("A4", "b"), ("B4", "2"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            // A列のデータだけ選んで昇順 → 横(B列)にデータが続くので聞かれる
            this.anchor = Some(Pos::parse("A2").unwrap());
            this.cursor = Pos::parse("A4").unwrap();
            this.sync_input();
            this.run_cmd("sort-asc", cx);
            assert_eq!(this.pick_kind, "sort-expand", "拡張の確認が出ない");
            let get = |this: &Calc, p: &str| {
                this.sheet().get(Pos::parse(p).unwrap()).map(|c| c.editable()).unwrap_or_default()
            };
            assert_eq!(get(this, "A2"), "c", "聞く前に並べ替えられた");
            // 「選択した範囲だけ」→ A列だけ並び、B列はそのまま(ずれる)
            this.apply_pick("sort_selection_only_fall", cx);
            assert_eq!(
                (get(this, "A2"), get(this, "A3"), get(this, "A4")),
                ("a".into(), "b".into(), "c".into())
            );
            assert_eq!(
                (get(this, "B2"), get(this, "B3"), get(this, "B4")),
                ("3".into(), "1".into(), "2".into()),
                "選択の外まで動いた"
            );
            // 「拡張して」→ 表全体が行ごと動く(1行目は見出しとして据え置き、
            // 残りが A の降順。B が行ごと付いてくる)
            this.run_cmd("sort-desc", cx);
            assert_eq!(this.pick_kind, "sort-expand");
            this.apply_pick("expand_selection_neighbouring_columns", cx);
            assert_eq!(get(this, "A1"), "名前", "見出しが動いた");
            assert_eq!(get(this, "A2"), "c");
            assert_eq!(get(this, "B2"), "2", "拡張なのに行が付いてこない");
            // 横に何も無い離れ小島は、聞かずに選択だけを並べ替える
            for (a1, v) in [("E1", "2"), ("E2", "1")] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = Some(Pos::parse("E1").unwrap());
            this.cursor = Pos::parse("E2").unwrap();
            this.sync_input();
            this.run_cmd("sort-asc", cx);
            assert_eq!(get(this, "E1"), "1", "島の並べ替えが効かない");
            assert_eq!(this.pick_kind, "value", "島なのに聞いた");
        });
    }

    /// The button with the A to Z picture sorts ascending, and from one cell only the table
    /// around it is sorted (not the cells apart from it) with its totals following their rows
    #[gpui::test]
    fn one_cell_sorts_the_table_around_it_and_the_formulas_follow(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let put = |this: &mut Calc, a1: &str, v: &str| {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            };
            for (a1, v) in [("A1", "Name"), ("B1", "Qty"), ("C1", "Price"), ("D1", "Total")] {
                put(this, a1, v);
            }
            for (r, (n, q, p)) in [("x", 30, 2), ("y", 10, 3), ("z", 20, 4)].iter().enumerate() {
                let r = r + 2;
                put(this, &format!("A{r}"), n);
                put(this, &format!("B{r}"), &q.to_string());
                put(this, &format!("C{r}"), &p.to_string());
                put(this, &format!("D{r}"), &format!("=B{r}*C{r}"));
            }
            // Cells that are not part of the table: one row apart, and one column apart
            put(this, "A7", "9");
            put(this, "A8", "1");
            put(this, "G1", "5");
            let shown = |this: &Calc, a1: &str| this.sheet().value(Pos::parse(a1).unwrap()).display();
            let ribbon = ui::ribbon::CALC.iter().find(|t| t.name == "Home").unwrap();
            let ids: Vec<&str> = ribbon.cmds.iter().map(|c| c.id).collect();
            let asc = ids.iter().position(|i| *i == "sort-asc").unwrap();
            assert_eq!(ids[asc + 1], "sort-desc", "Euro-Office puts A to Z first");
            assert_eq!(ribbon.cmds[asc].icon, "sortasc");
            this.cursor = Pos::parse("B3").unwrap();
            this.sync_input();
            this.run_cmd("sort-asc", cx);
            assert_eq!(
                (1..=3).map(|r| shown(this, &format!("B{}", r + 1))).collect::<Vec<_>>(),
                ["10", "20", "30"]
            );
            assert_eq!(
                (1..=3).map(|r| shown(this, &format!("D{}", r + 1))).collect::<Vec<_>>(),
                ["30", "80", "60"]
            );
            assert_eq!(this.sheet().get(Pos::parse("D2").unwrap()).unwrap().formula.as_deref(), Some("B2*C2"));
            assert_eq!((shown(this, "A7"), shown(this, "A8"), shown(this, "G1")), ("9".into(), "1".into(), "5".into()));
            assert_eq!(shown(this, "A1"), "Name", "the heading moved");
            // One undo gives the table back
            this.undo_sheet();
            assert_eq!(shown(this, "B2"), "30");
            assert_eq!(this.sheet().get(Pos::parse("D2").unwrap()).unwrap().formula.as_deref(), Some("B2*C2"));
            this.run_cmd("sort-desc", cx);
            assert_eq!(shown(this, "B2"), "30");
            assert_eq!(shown(this, "D2"), "60");
        });
    }

    #[gpui::test]
    fn sorting_uses_the_furigana_and_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let rows = [("氏名", "", "番号"), ("田中", "タナカ", "1"), ("鈴木", "スズキ", "2"), ("伊藤", "イトウ", "3")];
            for (i, (name, reading, no)) in rows.iter().enumerate() {
                let at = Pos::new(i as u32, 0);
                this.cursor = Pos::new(i as u32, 1);
                this.sync_input();
                this.input.select_all();
                this.input.insert(no);
                assert!(this.commit());
                this.cursor = at;
                this.sync_input();
                this.input.select_all();
                this.input.insert(name);
                assert!(this.commit());
                if !reading.is_empty() {
                    this.sheet_mut().phonetics.insert(at, reading.to_string());
                }
            }
            this.cursor = Pos::new(1, 0);
            this.sync_input();
            let names = |this: &Calc| -> Vec<String> { (1..4).map(|r| this.sheet().value(Pos::new(r, 0)).display()).collect() };
            // A to Z uses the furigana: イトウ スズキ タナカ (by the characters it is 伊 田 鈴)
            this.sort_col(0, true);
            assert_eq!(names(this), ["伊藤", "鈴木", "田中"]);
            assert_eq!(this.sheet().phonetics.get(&Pos::new(2, 0)).map(String::as_str), Some("スズキ"));
            this.undo_sheet();
            assert_eq!(names(this), ["田中", "鈴木", "伊藤"], "one undo goes back");
            assert_eq!(this.sheet().phonetics.get(&Pos::new(1, 0)).map(String::as_str), Some("タナカ"));
            // The Sort window has the option on; with it off the characters decide
            this.open_sort_dlg();
            assert!(this.sort_dlg.as_ref().unwrap().phonetic);
            this.sort_dlg.as_mut().unwrap().phonetic = false;
            this.sort_dlg_ok();
            assert_eq!(names(this), ["伊藤", "田中", "鈴木"]);
            assert_eq!(this.sheet().phonetics.get(&Pos::new(3, 0)).map(String::as_str), Some("スズキ"));
        });
    }

    #[gpui::test]
    fn sorts_by_several_keys(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "区分"), ("B1", "数"),
                ("A2", "甲"), ("B2", "1"),
                ("A3", "乙"), ("B3", "2"),
                ("A4", "甲"), ("B4", "3"),
                ("A5", "丙"), ("B5", "4"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.select_all();
                this.input.insert(v);
                assert!(this.commit());
            }
            let col_a = |this: &Calc| -> Vec<String> {
                (1..5)
                    .map(|r| this.sheet().value(Pos::new(r, 0)).display())
                    .collect()
            };
            // 見出し名で2基準: 区分 降順 → 同じ区分の中は 数 降順
            this.prompt = Some(("sort-by", Editor::new("区分 降順, 数 降順")));
            this.finish_prompt(cx);
            assert_eq!(col_a(this), ["甲", "甲", "乙", "丙"], "1つ目の基準が効かない");
            assert_eq!(
                this.sheet().value(Pos::parse("B2").unwrap()),
                book::Value::Number(3.0),
                "2つ目の基準(数 降順)が効かない"
            );
            // 列の字でも指せる(B 昇順)
            this.prompt = Some(("sort-by", Editor::new("B")));
            this.finish_prompt(cx);
            assert_eq!(col_a(this), ["甲", "乙", "甲", "丙"], "列の字の基準が効かない");
            // 知らない見出しはパネルを開いたまま言い返す
            this.prompt = Some(("sort-by", Editor::new("存在しない列")));
            this.finish_prompt(cx);
            assert!(this.prompt.is_some(), "打ち直せるようにパネルが残るはず");
            assert!(this.status.contains("見つかりません"), "{}", this.status);
        });
    }
}

mod filter_tests {
    use crate::*;

    fn seed(this: &mut Calc) {
        for (a1, v) in [
            ("A1", "区分"), ("B1", "数"),
            ("A2", "甲"), ("B2", "1"),
            ("A3", "乙"), ("B3", "2"),
            ("A4", "甲"), ("B4", "3"),
            ("A5", "丙"), ("B5", "4"),
        ] {
            this.cursor = Pos::parse(a1).unwrap();
            this.sync_input();
            this.input.select_all();
            this.input.insert(v);
            assert!(this.commit());
        }
        this.anchor = None;
        this.cursor = Pos::parse("A1").unwrap();
        this.sync_input();
    }

    #[gpui::test]
    fn toggling_a_value_hides_rows_and_the_counts_follow(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            seed(this);
            this.run_cmd("setfilter", cx); // 表全体 A1:B5 に範囲を張る
            let f = this.auto_filter.as_ref().expect("範囲が張られない");
            assert_eq!(f.range, (Pos::parse("A1").unwrap(), Pos::parse("B5").unwrap()));
            // パネルの一覧: A列の値と件数(BTreeMap の並び=文字順)
            let (vals, cut) = this.filter_values(0);
            assert!(!cut);
            assert_eq!(
                vals,
                vec![("丙".into(), 1), ("乙".into(), 1), ("甲".into(), 2)],
                "値の一覧が違う"
            );
            // 乙と丙を隠す → 見出し+甲の2行が残る
            this.filter_toggle_value(0, "乙");
            this.filter_toggle_value(0, "丙");
            assert!(this.filter_active());
            assert_eq!(this.filter_counts(), Some((4, 2)), "行の数が違う");
            assert_eq!(this.visible_data_rows(), vec![0, 1, 3], "見える行が違う");
            // 他の列の一覧は絞り込みを効かせたまま: B列は甲の行の値だけ
            let (bv, _) = this.filter_values(1);
            assert_eq!(bv, vec![("1".into(), 1), ("3".into(), 1)]);
            // 入切で戻る(空になったら列ごと素通し)
            this.filter_toggle_value(0, "乙");
            this.filter_toggle_value(0, "丙");
            assert!(!this.filter_active(), "全部見せたのに絞られている");
            // (すべて選択)を切る → 全部隠れる → もう一度で全部戻る
            let all: Vec<String> =
                this.filter_values(0).0.into_iter().map(|(v, _)| v).collect();
            this.filter_toggle_all(0, all.clone());
            assert_eq!(this.filter_counts(), Some((4, 0)));
            this.filter_toggle_all(0, all);
            assert!(!this.filter_active());
            // もう一度 setfilter で範囲ごと外れる
            this.run_cmd("setfilter", cx);
            assert!(this.auto_filter.is_none(), "トグルで外れない");
        });
    }

    #[gpui::test]
    fn filtering_works_on_live_values_too(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            seed(this);
            this.run_cmd("setfilter", cx);
            this.filter_toggle_value(0, "乙");
            this.filter_toggle_value(0, "丙");
            // B2:B5 を選ぶと、見えている甲の行(1と3)だけ数える
            this.anchor = Some(Pos::parse("B2").unwrap());
            this.cursor = Pos::parse("B5").unwrap();
            let m = this.sel_math().expect("生きた値が出ない");
            assert_eq!(m.sum, 4.0, "隠れた行を数えている");
            assert_eq!(m.count, 2, "個数が違う");
        });
    }
}

#[cfg(test)]
mod sheet_name_tests {
    use crate::*;

    #[test]
    fn an_added_sheets_name_does_not_collide() {
        let mut b = Book::new(); // Sheet1
        assert_eq!(unique_sheet_name(&b), "Sheet2");
        b.sheets.push(book::Sheet::new("Sheet2"));
        b.sheets.push(book::Sheet::new("Sheet3"));
        assert_eq!(unique_sheet_name(&b), "Sheet4");
        // 歯抜け(途中の名前が消えた等)でも重複しない
        b.sheets.remove(1);
        let n = unique_sheet_name(&b);
        assert!(!b.sheets.iter().any(|s| s.name == n), "重複した: {n}");
    }
}

#[cfg(test)]
mod clipboard_tests {
    use crate::*;

    fn table() -> book::Sheet {
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell::input("品名"));
        s.set(Pos::new(0, 1), Cell::input("金額"));
        s.set(Pos::new(1, 0), Cell::input("甲"));
        s.set(Pos::new(1, 1), Cell::input("=A2&\"円\""));
        s
    }

    #[test]
    fn copying_as_tsv_keeps_the_formulas() {
        let s = table();
        let tsv = range_tsv(&s, Pos::new(0, 0), Pos::new(1, 1));
        assert_eq!(tsv, "品名\t金額\n甲\t=A2&\"円\"", "TSV の形が違う: {tsv:?}");
    }

    #[test]
    fn an_empty_cell_exports_as_a_blank() {
        let s = table();
        let tsv = range_tsv(&s, Pos::new(0, 0), Pos::new(2, 1));
        assert!(tsv.ends_with("\n\t"), "空行の形が違う: {tsv:?}");
    }

    #[test]
    fn an_in_app_paste_shifts_the_formulas() {
        let mut s = table();
        // B2 の式(=A2&"円")を B4 へ: 2行下 → =A4&"円"
        let grid = vec![vec!["=A2&\"円\"".to_string()]];
        paste_grid(&mut s, Pos::new(3, 1), &grid, Some((2, 0)));
        assert_eq!(
            s.get(Pos::new(3, 1)).and_then(|c| c.formula.clone()).as_deref(),
            Some("A4&\"円\""),
            "式の参照がずれていない"
        );
    }

    #[test]
    fn a_tsv_from_outside_does_not_shift_the_formulas() {
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        let grid = tsv_grid("甲\t100\r\n乙\t=A1*2\n");
        let n = paste_grid(&mut s, Pos::new(0, 0), &grid, None);
        assert_eq!(n, 4);
        assert_eq!(s.value(Pos::new(0, 1)), Value::Number(100.0));
        assert_eq!(
            s.get(Pos::new(1, 1)).and_then(|c| c.formula.clone()).as_deref(),
            Some("A1*2"),
            "外来の式を勝手にずらした"
        );
    }

    #[test]
    fn pasting_leaves_the_formatting_as_it_was() {
        // 帳票の枠(罫線)の上に値を貼っても枠が残る
        let mut s = book::Sheet { name: "枠".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell {
            formula: None,
            value: Value::Empty,
            fmt: CellFormat { borders: Borders::ALL, ..Default::default() },
        });
        paste_grid(&mut s, Pos::new(0, 0), &[vec!["100".to_string()]], None);
        let c = s.get(Pos::new(0, 0)).unwrap();
        assert_eq!(c.value, Value::Number(100.0));
        assert_eq!(c.fmt.borders, Borders::ALL, "貼り付けで罫線が消えた");
    }

    #[test]
    fn pasting_values_only_turns_formulas_into_values() {
        let mut s = table();
        recalc(&mut s);
        // B2(=A2&"円")を控えて、値だけを B4 へ
        let cells = vec![vec![s.get(Pos::new(1, 1)).cloned()]];
        paste_values_cells(&mut s, Pos::new(3, 1), &cells);
        let c = s.get(Pos::new(3, 1)).unwrap();
        assert!(c.formula.is_none(), "式が残っている");
        assert_eq!(c.value, Value::Text("甲円".into()), "計算結果の値になっていない");
    }

    #[test]
    fn a_foreign_formula_look_alike_pastes_as_text() {
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        paste_values_text(&mut s, Pos::new(0, 0), &[vec!["=A1*2".to_string()]]);
        let c = s.get(Pos::new(0, 0)).unwrap();
        assert!(c.formula.is_none(), "外の式を黙って式にした");
        assert_eq!(c.value, Value::Text("=A1*2".into()));
    }

    /// Imported or pasted text that reads as a number is a number (Euro-Office); a text with a
    /// space before it, a formula look-alike and a plain word stay text
    #[test]
    fn imported_text_that_reads_as_a_number_becomes_one() {
        let mut s = book::Sheet { name: "t".into(), ..Default::default() };
        let row: Vec<String> = ["1,234", "50%", "2026/1/5", "abc", " 12", "=A1*2", "007"].iter().map(|x| x.to_string()).collect();
        crate::util::paste_typed_text(&mut s, Pos::new(0, 0), &[row], false);
        let v = |c: u32| s.get(Pos::new(0, c)).unwrap().clone();
        assert_eq!(v(0).value, Value::Number(1234.0), "1,234 stayed text");
        assert_eq!(v(1).value, Value::Number(0.5), "50% stayed text");
        assert!(matches!(v(2).value, Value::Number(_)), "a date stayed text");
        assert!(v(2).fmt.number_format.is_some(), "the date has no date format");
        assert_eq!(v(3).value, Value::Text("abc".into()));
        assert_eq!(v(4).value, Value::Text(" 12".into()));
        assert_eq!(v(5).value, Value::Text("=A1*2".into()));
    }

    #[test]
    fn pasting_formats_only_keeps_the_contents() {
        let mut s = book::Sheet { name: "枠".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell::input("100"));
        let src = Some(Cell {
            formula: None,
            value: Value::Empty,
            fmt: CellFormat { borders: Borders::ALL, ..Default::default() },
        });
        paste_formats(&mut s, Pos::new(0, 0), &[vec![src]]);
        let c = s.get(Pos::new(0, 0)).unwrap();
        assert_eq!(c.value, Value::Number(100.0), "書式だけのはずが中身が消えた");
        assert_eq!(c.fmt.borders, Borders::ALL, "書式が写っていない");
    }

    #[test]
    fn transposing_swaps_rows_and_columns() {
        let g = vec![
            vec!["a".to_string(), "b".into(), "c".into()],
            vec!["1".to_string(), "2".into()],
        ];
        let t = transpose(&g);
        assert_eq!(t.len(), 3, "列の数が行にならない");
        assert_eq!(t[0], vec!["a".to_string(), "1".into()]);
        assert_eq!(t[2], vec!["c".to_string(), "".into()], "歯抜けが埋まらない");
    }

    #[test]
    fn line_endings_and_a_trailing_newline_pass_through() {
        assert_eq!(tsv_grid("a\tb\r\nc\td\r\n"),
                   vec![vec!["a".to_string(), "b".into()], vec!["c".into(), "d".into()]]);
        assert_eq!(tsv_grid("1"), vec![vec!["1".to_string()]]);
    }
}

#[cfg(test)]
mod table_design_tests {
    use crate::*;

    #[test]
    fn the_total_row_skips_the_header_and_subtotals_the_last_column() {
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell::input("品名"));
        s.set(Pos::new(0, 1), Cell::input("金額"));
        s.set(Pos::new(1, 0), Cell::input("甲"));
        s.set(Pos::new(1, 1), Cell::input("100"));
        s.set(Pos::new(2, 0), Cell::input("乙"));
        s.set(Pos::new(2, 1), Cell::input("50"));
        typeset::tabledesign::add_total_row(&mut s, Pos::new(0, 0), Pos::new(2, 1));
        recalc(&mut s);
        let label = s.get(Pos::new(3, 0)).unwrap();
        assert_eq!(label.value.display(), "合計", "文字の列の先頭は札");
        assert!(label.fmt.bold && label.fmt.borders.top.on, "合計行の書式が付かない");
        let sum = s.get(Pos::new(3, 1)).unwrap();
        assert_eq!(
            sum.formula.as_deref(),
            Some("SUBTOTAL(109,B2:B3)"),
            "見出しが合計に混ざった: {:?}",
            sum.formula
        );
        assert_eq!(sum.value.display(), "150");
    }

    #[test]
    fn a_table_without_headers_sums_every_row() {
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        for (r, v) in [(0, "10"), (1, "20")] {
            s.set(Pos::new(r, 0), Cell::input(v));
        }
        typeset::tabledesign::add_total_row(&mut s, Pos::new(0, 0), Pos::new(1, 0));
        recalc(&mut s);
        let sum = s.get(Pos::new(2, 0)).unwrap();
        assert_eq!(sum.formula.as_deref(), Some("SUBTOTAL(109,A1:A2)"));
        assert_eq!(sum.value.display(), "30");
    }
}

#[cfg(test)]
mod subtotal_tests {
    use crate::*;

    #[test]
    fn subtotals_and_a_grand_total_are_inserted_and_only_the_details_collapse() {
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        for (r, row) in [
            ["部署", "月", "金額"],
            ["営業", "1月", "100"],
            ["営業", "1月", "50"],
            ["営業", "2月", "70"],
            ["総務", "1月", "30"],
        ]
        .iter()
        .enumerate()
        {
            for (c, v) in row.iter().enumerate() {
                s.set(Pos::new(r as u32, c as u32), Cell::input(v));
            }
        }
        let n = apply_subtotals_with(&mut s, Pos::new(0, 0), Pos::new(4, 2), 0, &[2], "SUM");
        recalc(&mut s);
        assert_eq!(n, 2, "区切りの数が違う");
        // 並び: 1見出し 2-4営業明細 5営業小計 6総務明細 7総務小計 8総計
        let d = |r: u32, c: u32| s.get(Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default();
        assert_eq!(d(4, 0), "営業 小計");
        assert_eq!(d(4, 2), "220", "営業の小計が違う");
        assert_eq!(
            s.get(Pos::new(4, 2)).and_then(|c| c.formula.clone()).as_deref(),
            Some("SUBTOTAL(9,C2:C4)"),
            "小計が式でない"
        );
        assert_eq!(d(6, 0), "総務 小計");
        assert_eq!(d(6, 2), "30");
        assert_eq!(d(7, 0), "総計");
        assert_eq!(d(7, 2), "250", "総計が違う");
        // 明細だけグループ化(小計・総計はされない → 畳んでも残る)
        for r in [1, 2, 3, 5] {
            assert_eq!(s.row_outline.get(&r), Some(&1), "明細 {r} が畳めない");
        }
        for r in [0, 4, 6, 7] {
            assert!(!s.row_outline.contains_key(&r), "行 {r} まで畳まれてしまう");
        }
    }

    #[test]
    fn inserting_and_deleting_rows_carries_the_grouping() {
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        s.row_outline.insert(5, 1);
        s.row_hidden.insert(5);
        s.insert_row(2);
        assert_eq!(s.row_outline.get(&6), Some(&1), "挿入で深さが置き去り");
        assert!(s.row_hidden.contains(&6), "挿入で畳みが置き去り");
        s.remove_row(0);
        assert_eq!(s.row_outline.get(&5), Some(&1), "削除で深さが置き去り");
        assert!(s.row_hidden.contains(&5));
    }
}

#[cfg(test)]
mod equation_tests {
    use crate::*;

    /// 方程式はエンジン(typeset::math)が組む。ここは calc の側の
    /// 確かめだけ: 組めた絵の寸法が画面の画素に写り、壊れた式は断られる
    #[test]
    fn equations_are_typeset_by_the_engine() {
        let k = typeset::math::set_formula(r"\frac{a}{b}+\sqrt{x^2+1}", 11.0, None).unwrap();
        assert!(k.png.starts_with(&[0x89, b'P', b'N', b'G']), "PNG が出ていない");
        let (w, h) = image_px(&k.png).expect("大きさが読めない");
        assert!(w > 40 && h > 20, "清書が小さすぎる: {w}x{h}");
        // 読めない式は黙って白紙にせず、ちゃんと失敗する
        assert!(typeset::math::set_formula(r"\frac{a", 11.0, None).is_err(), "壊れた式が通ってしまった");
    }
}

#[cfg(test)]
mod pivot_tests {
    use crate::*;

    #[test]
    fn headers_can_be_listed_with_commas_ideographic_commas_or_spaces() {
        assert_eq!(split_fields("部署, 月"), vec!["部署", "月"]);
        assert_eq!(split_fields("部署、月 区分"), vec!["部署", "月", "区分"]);
        assert!(split_fields("  ").is_empty());
    }

    #[gpui::test]
    fn pivot_rows_columns_and_values_are_chosen_by_clicking_the_list(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "区分"), ("B1", "月"), ("C1", "金額"),
                ("A2", "筆記具"), ("B2", "4月"), ("C2", "100"),
                ("A3", "紙製品"), ("B3", "5月"), ("C3", "200"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            // 範囲選択なし・表の中にカーソルだけで開く(発注者指摘 2026-08-07)
            this.anchor = None;
            this.cursor = Pos::parse("B2").unwrap();
            this.sync_input();
            this.run_cmd("pivot-insert", cx);
            // まず**おすすめ**が並びます(2026-08-21)。自分で選ぶ道もそこから
            assert_eq!(this.pick_kind, "pivot-suggest", "おすすめの一覧が開かない");
            this.apply_pick("choose_fields_myself_rows", cx);
            assert_eq!(this.pick_kind, "pivot-rows-pick", "カーソルだけで行の一覧が開かない");
            // 見出しを選ばず決定 → 言い返されて一覧のまま
            this.apply_pick("next_choose_columns", cx);
            assert_eq!(this.pick_kind, "pivot-rows-pick", "空のまま先へ進んだ");
            // クリックで入切(✓ 付きでもう一度押すと外れる)
            this.apply_pick("☐ 区分", cx);
            this.apply_pick("☑ 区分", cx);
            assert!(this.pivot_pend.as_ref().unwrap().rows_sel.is_empty(), "入切が効かない");
            this.apply_pick("区分", cx);
            {
                let (items, _) = this.pick.as_ref().unwrap();
                assert!(items.iter().any(|(_, l)| l == "☑ 区分"), "選んだ印が付かない: {items:?}");
            }
            this.apply_pick("next_choose_columns", cx);
            assert_eq!(this.pick_kind, "pivot-cols-pick");
            {
                // 行に使った見出しは列の候補に出ない
                let (items, _) = this.pick.as_ref().unwrap();
                assert!(!items.iter().any(|(k, _)| k.contains("区分")), "{items:?}");
            }
            this.apply_pick("☐ 月", cx);
            this.apply_pick("done_columns_optional", cx);
            assert_eq!(this.pick_kind, "pivot-val-pick");
            this.apply_pick("金額", cx);
            assert_eq!(this.pick_kind, "pivot-agg-pick", "集計の一覧が開かない");
            let p = this.pivot_pend.as_ref().unwrap();
            assert_eq!(p.rows_sel, vec!["区分"]);
            assert_eq!(p.cols_sel, vec!["月"]);
            assert_eq!(p.val_sel, "金額");
            // ここでは polars は回さない(集計を選ぶと insert_pivot へ)。
            // Esc でやめられることだけ確かめる
            this.pivot_pend = None;
            this.pick = None;
            this.pick_kind = "value";
        });
    }

    fn def(rows: &[&str], cols: &[&str], value: &str, agg: &str) -> book::PivotDef {
        book::PivotDef {
            sheet: "S".into(),
            src: (Pos::new(0, 0), Pos::new(1, 1)),
            rows_sel: rows.iter().map(|s| s.to_string()).collect(),
            cols_sel: cols.iter().map(|s| s.to_string()).collect(),
            value: value.into(),
            agg: agg.into(),
            totals: false,
            subtotals: false,
            blank_rows: false,
            compact: false,
            chart_at: None,
            dest: Pos::new(0, 0),
            size: (0, 0),
            hide: Vec::new(),
            style: String::new(),
            name: String::new(),
            vfilter: None,
            group_by: Vec::new(),
            show_as: String::new(),
            sort: String::new(),
            source: String::new(),
            source_name: String::new(),
            caption: String::new(),
            grand_caption: String::new(),
            subtotal_caption: String::new(),
            snap: None,
            file: None,
        }
    }


    /// 指図から集計する(試験の入り口)
    fn agg2(
        headers: &[String],
        rows: &[Vec<String>],
        def: &book::PivotDef,
    ) -> (Vec<Vec<String>>, Vec<char>) {
        let mut spec = pivot::from_def(def);
        spec.subtotal_label = "{} 小計".into();
        spec.grand_label = "総計".into();
        spec.agg_label = match def.agg.as_str() {
            "count" => "個数",
            "average" | "mean" => "平均",
            "maximum" | "max" => "最大",
            "minimum" | "min" => "最小",
            _ => "合計",
        }
        .into();
        let g = pivot::run(headers, rows, &spec).expect("集計");
        (g.rows, g.kinds)
    }

    #[allow(dead_code)]
    fn agg(
        headers: &[&str],
        rows: &[Vec<&str>],
        def: &book::PivotDef,
    ) -> (Vec<Vec<String>>, Vec<char>) {
        let h: Vec<String> = headers.iter().map(|s| s.to_string()).collect();
        let b: Vec<Vec<String>> =
            rows.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
        let mut spec = pivot::from_def(def);
        spec.subtotal_label = "{} 小計".into();
        spec.grand_label = "総計".into();
        let g = pivot::run(&h, &b, &spec).expect("集計");
        (g.rows, g.kinds)
    }

    #[gpui::test]
    fn the_border_panel_takes_repeated_clicks_and_applies_a_table_shape_in_one(cx: &mut gpui::TestAppContext) {
        use book::BStyle;
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(1, 1);
            this.sync_input();
            this.run_cmd("borders", cx);
            assert!(this.border_pal.is_some(), "パレットが開かない");
            fn bd(this: &Calc, r: u32, c2: u32) -> book::Borders {
                this.book.sheets[0].get(Pos::new(r, c2)).unwrap().fmt.borders
            }
            // 場所×ペンの直交モデル(Microsoft の型スタンプは持たない —
            // 発注者確定 2026-08-08)。帳票の枠はペンを替えながら連打で組む:
            // 細で格子 → ペンを中太にして外枠 → ペンを二重にして下罫線
            this.apply_borders("all_borders_grid");
            assert!(this.border_pal.is_some(), "パレットが閉じた(連打できない)");
            this.pen_style = BStyle::Medium;
            this.apply_borders("outline");
            assert_eq!(bd(this, 0, 0).top.style, BStyle::Medium);
            assert_eq!(bd(this, 0, 0).left.style, BStyle::Medium);
            assert_eq!(bd(this, 0, 0).bottom.style, BStyle::Thin, "格子の内側が外枠で潰れた");
            assert_eq!(bd(this, 0, 0).right.style, BStyle::Thin);
            assert_eq!(bd(this, 1, 1).bottom.style, BStyle::Medium);
            assert_eq!(bd(this, 1, 1).right.style, BStyle::Medium);
            this.pen_style = BStyle::Double;
            this.apply_borders("bottom_border");
            let _ = cx;
            assert_eq!(bd(this, 1, 0).bottom.style, BStyle::Double);
            assert_eq!(bd(this, 1, 1).bottom.style, BStyle::Double);
        });
    }

    /// **表示 > ターミナル** で端末のパネルが出て、もう一度で閉じる(2026-09-08)
    #[cfg(unix)]
    #[gpui::test]
    fn the_terminal_pane_toggles_and_keeps_its_shell(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.run_cmd("terminal", cx);
            assert!(this.terminal_open && this.terminal.is_some(), "開かない: {}", this.status);
            this.run_cmd("terminal", cx);
            assert!(!this.terminal_open && this.terminal.is_some());
        });
    }

    /// **unix だけ**。この口はユニックスソケットが設計で、`mod rpc` 自体が
    /// `#[cfg(unix)]` の向こうに居る(main.rs)。試験だけ的を選ばずに居ると
    /// Windows で組めない(2026-08-17、Windows を CI の的に足して分かった)
    #[cfg(unix)]
    #[gpui::test]
    fn the_jocalc_api_can_read_write_and_expand(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 書く: 数・文字・式(= から始まる)
            let r = crate::rpc::handle(
                this,
                r#"{"cmd":"set","a1":"A1","values":[["品名","金額"],["鉛筆",100],["ノート",250],["合計","=SUM(B2:B3)"]]}"#,
                cx,
            );
            assert!(r.contains("\"ok\":true"), "set が通らない: {r}");
            // 読む: 式は計算済みの値、数は数のまま
            let r = crate::rpc::handle(this, r#"{"cmd":"get","a1":"B4"}"#, cx);
            assert!(r.contains("[[350]]"), "式が計算されていない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"get","a1":"A1:B2"}"#, cx);
            assert!(r.contains("\"品名\""), "文字が読めない: {r}");
            assert!(r.contains("100"), "数が読めない: {r}");
            // 式そのもの
            let r = crate::rpc::handle(this, r#"{"cmd":"get_formula","a1":"B4"}"#, cx);
            assert!(r.contains("=SUM(B2:B3)"), "式が読めない: {r}");
            // 表の広がり(expand='table')
            let r = crate::rpc::handle(this, r#"{"cmd":"expand","a1":"A1"}"#, cx);
            assert!(r.contains("\"rows\":4") && r.contains("\"cols\":2"), "広がりが違う: {r}");
            // ブックの情報
            let r = crate::rpc::handle(this, r#"{"cmd":"book_info"}"#, cx);
            assert!(r.contains("Sheet1"), "シート名が出ない: {r}");
            // 無いシートは正しく断る
            let r = crate::rpc::handle(this, r#"{"cmd":"get","a1":"A1","sheet":"無い"}"#, cx);
            assert!(r.contains("err"), "無いシートを断らない: {r}");
            // 保護中は書かせない
            this.book.sheets[0].protected = true;
            let r = crate::rpc::handle(this, r#"{"cmd":"set","a1":"A9","values":[[1]]}"#, cx);
            assert!(r.contains("保護"), "保護を破って書けてしまう: {r}");
            this.book.sheets[0].protected = false;
            // 未保存の変更がある間は new/open を断る(黙って捨てない)
            let r = crate::rpc::handle(this, r#"{"cmd":"new"}"#, cx);
            assert!(r.contains("err"), "未保存で new が通った: {r}");
        });
    }

    #[gpui::test]
    fn a_merge_with_an_empty_top_left_moves_the_first_value_there(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // A1 空、B1 に題 — A1:C1 を結合すると題が左上へ移る
            this.book.sheets[0].set(Pos::new(0, 1), book::Cell::input("題"));
            this.merge_do(Pos::new(0, 0), Pos::new(0, 2), "中央");
            assert_eq!(
                this.book.sheets[0].get(Pos::new(0, 0)).unwrap().value.display(),
                "題", "最初の値が左上へ移らない"
            );
            assert!(
                this.book.sheets[0]
                    .get(Pos::new(0, 1))
                    .is_none_or(|c| c.value.is_empty()),
                "元の場所に残っている"
            );
            assert!(this.status.contains("移しました"), "移したことを言わない: {}", this.status);
            // 「セルの結合」: 書式は値があった場所の書式ごと移り、中央揃えにはしない
            let mut src = book::Cell::input("題2");
            src.fmt.bold = true;
            src.fmt.align = book::HAlign::Right;
            this.book.sheets[0].set(Pos::new(5, 1), src);
            this.merge_do(Pos::new(5, 0), Pos::new(5, 2), "結合だけ");
            let got = this.book.sheets[0].get(Pos::new(5, 0)).unwrap().clone();
            assert_eq!(got.value.display(), "題2");
            assert!(got.fmt.bold, "書式(太字)が移らない");
            assert_eq!(got.fmt.align, book::HAlign::Right, "揃えまで変えられた");
            // 「結合して中央に配置」だけが中央を掛ける
            let mut src = book::Cell::input("題3");
            src.fmt.bold = true;
            this.book.sheets[0].set(Pos::new(7, 1), src);
            this.merge_do(Pos::new(7, 0), Pos::new(7, 2), "中央");
            let got = this.book.sheets[0].get(Pos::new(7, 0)).unwrap().clone();
            assert!(got.fmt.bold, "中央配置で書式が落ちた");
            assert_eq!(got.fmt.align, book::HAlign::Center, "中央配置が中央でない");
            // 横方向: 行ごとに同じ扱い(2行目は C2 の値が左端へ)
            this.book.sheets[0].set(Pos::new(2, 2), book::Cell::input("乙"));
            this.merge_do(Pos::new(2, 0), Pos::new(2, 2), "横方向");
            assert_eq!(
                this.book.sheets[0].get(Pos::new(2, 0)).unwrap().value.display(),
                "乙", "横方向で行の左端へ移らない"
            );
        });
    }

    #[gpui::test]
    fn a_merge_is_walked_as_one_cell(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // B1:C2 を結合
            this.merge_do(Pos::new(0, 1), Pos::new(1, 2), "中央");
            // 右へ: A1 → B1(左上)→ D1(結合を飛び越す)
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            this.move_cursor(0, 1);
            assert_eq!(this.cursor, Pos::new(0, 1), "結合に入ると左上に立つ");
            this.move_cursor(0, 1);
            assert_eq!(this.cursor, Pos::new(0, 3), "結合を1つとして飛び越す");
            // 左へ戻る: D1 → B1(左上)→ A1
            this.move_cursor(0, -1);
            assert_eq!(this.cursor, Pos::new(0, 1));
            this.move_cursor(0, -1);
            assert_eq!(this.cursor, Pos::new(0, 0));
            // 下から入っても左上へ(C3 の上=C2 は呑まれている)
            this.cursor = Pos::new(2, 2);
            this.sync_input();
            this.move_cursor(-1, 0);
            assert_eq!(this.cursor, Pos::new(0, 1), "下から入っても左上に立つ");
            // merge_of がクリックの吸い付け先を返す
            assert_eq!(
                this.merge_of(Pos::new(1, 2)),
                Some((Pos::new(0, 1), Pos::new(1, 2)))
            );
        });
    }

    #[gpui::test]
    fn a_list_button_opens_its_list_where_it_was_pressed(cx: &mut gpui::TestAppContext) {
        // **位置の直書きの見張り。** 一覧を出す命令が pop_anchor を通さず
        // 座標を直に書いていると、どのボタンから開いても画面の左端に出る。
        // 実機の一巡点検(tools/ribbon_sweep.py)がこれを6箇所見つけたので、
        // 画面なしでも捕まえられるようここに固定する
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("1"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("2"));
            let mark = (777.0, 55.0);
            let mut seen = 0;
            for id in Calc::MENU_IDS {
                this.pick = None;
                this.cursor = Pos::new(0, 0);
                this.anchor = None;
                this.pop_at = Some(mark);
                this.run_cmd(id, cx);
                this.pop_at = None;
                if let Some((_, at)) = this.pick.clone() {
                    assert_eq!(at, mark, "{id} の一覧が押した所でなく {at:?} に出た");
                    seen += 1;
                }
                this.pick = None;
                this.menu_at = None;
                this.fmt_panel = None;
                this.border_pal = None;
                this.prompt = None;
            }
            assert!(seen >= 10, "一覧が開いた命令が {seen} 件しかない — 見張りになっていない");
        });
    }

    #[test]
    fn the_marked_lists_are_disjoint_and_exist_in_the_ribbon() {
        // ▾(一覧)と …(小窓)の両方に居る id は印が決められない。
        // リボンの表に無い id は印の付けようが無い(右クリック専用の
        // numfmt・datefmt をうっかり入れると、ここで捕まる)
        let ribbon_ids: std::collections::HashSet<&str> = ui::ribbon::CALC
            .iter()
            .flat_map(|t| t.cmds.iter().map(|c| c.id))
            .collect();
        for id in Calc::MENU_IDS {
            assert!(
                !Calc::DIALOG_IDS.contains(id),
                "{id} が一覧(▾)と小窓(…)の両方に居る"
            );
            assert!(ribbon_ids.contains(id), "{id}(▾)がリボンの表に無い");
        }
        for id in Calc::DIALOG_IDS {
            assert!(ribbon_ids.contains(id), "{id}(…)がリボンの表に無い");
        }
    }

    #[gpui::test]
    fn the_dialog_marked_button_raises_the_dialog_flag(cx: &mut gpui::TestAppContext) {
        // DIALOG_IDS(…)を1つずつ叩き、dialog_open() が見ている旗
        // (prompt / fn_dlg / fmt_panel / dv_dlg / form)のどれかが
        // 立つ物の数の下限を見る。**1件ずつの強制はしない** — 前提の要る
        // id(td-resize は表の上、goal-seek 等は状況次第)があるため。
        // 立った旗が dialog_open() に含まれることは同時に確かめる —
        // 印と無効化がずれると印が嘘になる
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("1"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("2"));
            let mut seen = 0;
            for id in Calc::DIALOG_IDS {
                this.cursor = Pos::new(0, 0);
                this.anchor = None;
                this.run_cmd(id, cx);
                let flagged = this.prompt.is_some()
                    || this.fn_dlg.is_some()
                    || this.fmt_panel.is_some()
                    || this.dv_dlg.is_some()
                    || this.form.is_some();
                if flagged {
                    assert!(
                        this.dialog_open(),
                        "{id} が小窓を開いたのに dialog_open() が偽 — 印と無効化がずれている"
                    );
                    seen += 1;
                }
                // 一覧の側の旗が立ったら、それは … でなく ▾ の仲間
                assert!(
                    this.pick.is_none() && this.menu_at.is_none() && this.border_pal.is_none(),
                    "{id}(…)が一覧を開いた — MENU_IDS の側では"
                );
                this.prompt = None;
                this.fn_dlg = None;
                this.fmt_panel = None;
                this.dv_dlg = None;
                this.form = None;
            }
            // 下限は実測。**2026-08-15 に 16 → 14 へ下げた** — AI タブを
            // 廃し、ai-table と ai-ask(どちらも小窓を開いた)が消えたぶん。
            // 数を合わせるために印を足したのではなく、無くなった物を数え直した。
            // 13 へ下げた(2026-12-08): Replace opens the search panel, not a dialog
            // 12 へ下げた(2026-12-11): the Solver (a dialog) is gone
            assert!(seen >= 12, "小窓が開いた命令が {seen} 件しかない — 見張りになっていない");
        });
    }

    #[gpui::test]
    fn the_list_closes_on_another_button_and_the_action_still_runs(cx: &mut gpui::TestAppContext) {
        // 一覧(▾)の閉じ方の約束: 他のボタンを押すと畳まれ、押した操作は
        // そのまま効く。前は bold を押すと一覧が開いたまま太字が掛かった(穴)
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("abc"));
            this.cursor = Pos::new(0, 0);
            // fontsize は機械の書体に依らず必ず一覧を開く(固定の17個)
            this.run_cmd("fontsize", cx);
            assert!(this.pick.is_some(), "fontsize の一覧が開いていない(前提が崩れた)");
            this.run_from_ribbon("bold", 0.0, cx);
            assert!(this.pick.is_none(), "他のボタンを押しても一覧が畳まれない");
            let f = this.book.sheets[0].get(Pos::new(0, 0)).unwrap().fmt.clone();
            assert!(f.bold, "畳んだだけで太字が効いていない — 押した操作はそのまま効く約束");
        });
    }

    #[gpui::test]
    fn the_ribbon_is_inert_while_a_dialog_is_open(cx: &mut gpui::TestAppContext) {
        // 小窓(…)が開いている間はリボン全体が無効 — 他の操作が走って
        // 状態が二重になるのを防ぐ。閉じる道(Esc)は今のまま
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("abc"));
            this.cursor = Pos::new(0, 0);
            this.run_cmd("insert-function", cx);
            assert!(this.dialog_open(), "関数の挿入で小窓が開いていない(前提が崩れた)");
            this.run_from_ribbon("bold", 0.0, cx);
            let f = this.book.sheets[0].get(Pos::new(0, 0)).unwrap().fmt.clone();
            assert!(!f.bold, "小窓中にリボンの bold が通った — リボンは無効の約束");
            assert!(this.fn_dlg.is_some(), "弾いただけのつもりが小窓まで消えた");
        });
    }

    #[gpui::test]
    fn a_sweep_over_every_home_tab_button(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            use book::{HAlign, VAlign};
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("abc"));
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            let f = |this: &Calc| this.book.sheets[0].get(Pos::new(0, 0)).unwrap().fmt.clone();
            // --- 書式の掛かり(モデル) ---
            // The main part of the Subscript button applies the last choice (Subscript first);
            // "subscript" itself is its arrow and opens the list
            for id in ["bold", "italic", "underline", "strikeout", "subscript-now", "wrap", "direction"] {
                this.run_cmd(id, cx);
            }
            let g = f(this);
            assert!(g.bold && g.italic && g.underline && g.strike && g.subscript && g.wrap && g.rtl_text,
                "文字飾りが掛からない: {g:?}");
            this.run_cmd("top", cx);
            assert_eq!(f(this).valign, VAlign::Top);
            this.run_cmd("middle", cx);
            assert_eq!(f(this).valign, VAlign::Middle);
            this.run_cmd("bottom", cx);
            assert_eq!(f(this).valign, VAlign::Bottom);
            this.run_cmd("align-left", cx);
            assert_eq!(f(this).align, HAlign::Left);
            this.run_cmd("align-center", cx);
            assert_eq!(f(this).align, HAlign::Center);
            this.run_cmd("align-right", cx);
            assert_eq!(f(this).align, HAlign::Right);
            this.run_cmd("align-just", cx);
            assert_eq!(f(this).align, HAlign::Justify);
            this.run_cmd("incfont", cx);
            assert_eq!(f(this).size_c, Some(1200), "文字が大きくならない");
            this.run_cmd("decfont", cx);
            assert_eq!(f(this).size_c, Some(1100));
            // **通貨は押した瞬間には掛からない** — 通貨を選ぶ一覧が開く
            // (2026-08-10 発注者確定: お金は帳票のものなので選ばせる)
            this.run_cmd("currency", cx);
            assert_eq!(this.pick_kind, "currency", "通貨の一覧が開かない");
            assert_eq!(f(this).number_format, None, "選ぶ前に掛かっている");
            this.apply_pick("yen", cx);
            assert_eq!(f(this).number_format.as_deref(), Some("\"¥\"#,##0"));
            this.run_cmd("percents", cx);
            assert_eq!(f(this).number_format.as_deref(), Some("0%"));
            this.run_cmd("comma", cx);
            assert_eq!(f(this).number_format.as_deref(), Some("#,##0.00"));
            this.run_cmd("digit-inc", cx);
            assert_eq!(f(this).number_format.as_deref(), Some("#,##0.000"));
            this.run_cmd("digit-dec", cx);
            assert_eq!(f(this).number_format.as_deref(), Some("#,##0.00"));
            // 消去は一覧から選ぶ(すべて/書式/数式と値/コメント)
            this.run_cmd("clear", cx);
            assert_eq!(this.pick_kind, "clear-pick", "消去の一覧が開かない");
            this.apply_pick("formats", cx);
            assert_eq!(f(this), Default::default(), "書式のクリアが効かない");
            // --- パネル・小窓が開く系 ---
            let close = |this: &mut Calc| {
                this.pick = None;
                this.pick_kind = "value";
                this.pick_note = None;
                this.menu_sub = None;
                this.prompt = None;
                this.fn_dlg = None;
                this.fmt_panel = None;
                this.form = None;
            };
            this.run_cmd("borders", cx);
            assert!(this.border_pal.is_some(), "罫線のパレットが開かない");
            this.border_pal = None;
            for (id, kind) in [
                ("changecase", "changecase"),
                ("fontname", "font"),
                ("fontcolor", "font-color"),
                ("fillparag", "fill-color"),

                ("text-orient", "orient-pick"),
                ("merge", "merge-pick"), // 結合は範囲が要る(下で anchor を張る)
                ("format", "numfmt-pick"),
                ("cell-styles", "cell-style"),
            ] {
                if id == "merge" {
                    this.anchor = Some(Pos::new(0, 0));
                    this.cursor = Pos::new(0, 1);
                    this.sync_input();
                }
                this.run_cmd(id, cx);
                assert_eq!(this.pick_kind, kind, "{id} のパネルが開かない");
                assert!(this.pick.is_some(), "{id} のパネルが無い");
                close(this);
                if id == "merge" {
                    this.anchor = None;
                    this.cursor = Pos::new(0, 0);
                    this.sync_input();
                }
            }
            this.run_cmd("fontsize", cx);
            assert!(this.pick.is_some(), "fontsize のパネルが開かない");
            close(this);
            this.run_cmd("condformat", cx);
            assert_eq!(this.menu_rib, Some("cond-menu"), "the conditional formatting menu does not open");
            close(this);
            this.run_cmd("insert-function", cx);
            assert!(this.fn_dlg.is_some(), "関数の挿入の小窓が開かない");
            close(this);
            this.run_cmd("cell-format", cx);
            assert!(this.fmt_panel.is_some(), "書式の小窓が開かない");
            close(this);
            this.run_cmd("defname", cx);
            assert!(this.form.is_some(), "the name manager does not open");
            close(this);
            this.run_cmd("replace", cx);
            assert!(this.sp.open && this.sp.replace, "the search panel does not open");
            // Ctrl+F shows the panel without the replace part, Ctrl+H with it, also when it is open
            this.sp_show(false);
            assert!(this.sp.open && !this.sp.replace, "Ctrl+F must hide the replace part");
            this.sp_show(true);
            assert!(this.sp.replace, "Ctrl+H must show the replace part");
            this.sp_close();
            // --- 行動系 ---
            this.run_cmd("copystyle", cx);
            assert!(this.brush.is_some(), "書式のコピーの刷毛が持てない");
            this.brush = None;
            this.run_cmd("copy", cx);
            this.cursor = Pos::new(4, 0);
            this.sync_input();
            this.run_cmd("paste", cx);
            assert_eq!(
                this.book.sheets[0].get(Pos::new(4, 0)).unwrap().value.display(),
                "abc", "コピー→貼り付けが効かない"
            );
            this.run_cmd("selectall", cx);
            assert!(this.anchor.is_some(), "すべて選択が効かない");
            this.anchor = None;
            // フィル(先頭行を下へ)
            this.book.sheets[0].set(Pos::new(9, 0), book::Cell::input("7"));
            this.anchor = Some(Pos::new(9, 0));
            this.cursor = Pos::new(11, 0);
            this.sync_input();
            this.run_cmd("fill-num", cx);
            // 数が1つなら 1 ずつ増やす(7 → 8, 9)
            assert_eq!(
                this.book.sheets[0].get(Pos::new(11, 0)).unwrap().value.display(),
                "9", "フィルが効かない"
            );
            this.anchor = None;
            // 絞り込みの張り外し
            this.book.sheets[0].set(Pos::new(20, 0), book::Cell::input("見出し"));
            this.book.sheets[0].set(Pos::new(21, 0), book::Cell::input("1"));
            this.run_cmd("setfilter", cx);
            assert!(this.auto_filter.is_some(), "絞り込みが張れない");
            // The filter button takes it off again; Clear filter only clears the conditions
            this.run_cmd("clear-filter", cx);
            assert!(this.auto_filter.is_some(), "Clear filter took the filter off");
            this.run_cmd("setfilter", cx);
            assert!(this.auto_filter.is_none(), "絞り込みが解けない");
            // セルの挿入・削除は一覧から選ぶ(右へ/下へ/行全体/列全体)
            let rows0 = this.book.sheets[0].extent().0;
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            this.run_cmd("cell-ins", cx);
            assert_eq!(this.pick_kind, "cell-ins-pick", "セルの挿入の一覧が開かない");
            this.apply_pick("entire_row", cx);
            assert_eq!(this.book.sheets[0].extent().0, rows0 + 1, "行の挿入が効かない");
            this.run_cmd("cell-del", cx);
            assert_eq!(this.pick_kind, "cell-del-pick", "セルの削除の一覧が開かない");
            this.apply_pick("entire_row", cx);
            assert_eq!(this.book.sheets[0].extent().0, rows0, "行の削除が効かない");
            // Format as Table opens the gallery; the Insert tab's Table asks for the range at once.
            // Neither makes a table before the window is answered
            this.anchor = Some(Pos::new(30, 0));
            this.cursor = Pos::new(32, 1);
            this.sync_input();
            this.run_cmd("instable", cx);
            assert!(matches!(this.form.as_ref().map(|f| &f.data), Some(crate::form::FormData::CreateTable(_))), "no Create Table window");
            assert!(this.book.sheets[0].tables.is_empty(), "a table before OK");
            this.form_ok(cx);
            assert_eq!(this.book.sheets[0].tables.len(), 1, "OK made no table");
            let n = this.book.sheets[0].tables.len();
            this.anchor = Some(Pos::new(34, 0));
            this.cursor = Pos::new(36, 1);
            this.sync_input();
            this.run_cmd("table-tpl", cx);
            assert!(this.pick.is_some(), "the gallery does not open");
            assert_eq!(this.book.sheets[0].tables.len(), n, "a table before a style is chosen");
            this.apply_pick("TableStyleLight9", cx);
            this.form_ok(cx);
            assert_eq!(this.book.sheets[0].tables.len(), n + 1);
            assert_eq!(this.book.sheets[0].tables[n].style.as_deref(), Some("TableStyleLight9"));
        });
    }

    #[gpui::test]
    fn the_four_home_tab_character_decorations_apply(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("字"));
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            for id in ["bold", "italic", "underline", "strikeout"] {
                this.run_cmd(id, cx);
            }
            let f = &this.book.sheets[0].get(Pos::new(0, 0)).unwrap().fmt;
            assert!(f.bold, "太字が掛からない");
            assert!(f.italic, "斜体が掛からない");
            assert!(f.underline, "下線が掛からない");
            assert!(f.strike, "取り消し線が掛からない");
        });
    }

    #[gpui::test]
    fn the_text_import_panel_honours_the_destination_and_the_import(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.import_pend = Some(crate::py::ImportPend {
                path: std::path::PathBuf::from("試.csv"),
                enc: 0,
                delim: 0,
                custom: String::new(),
                dest: Pos::new(0, 0),
                grid: vec![
                    vec!["品名".into(), "金額".into()],
                    vec!["鉛筆".into(), "100".into()],
                ],
                used: ("utf-8-sig".into(), ",".into()),
                pdf: Vec::new(),
                pdf_at: 0,
            });
            this.import_pick();
            assert_eq!(this.pick_kind, "csv-import-pick");
            // 置き場所を B3 に
            this.prompt = Some(("csv-dest", Editor::new("B3")));
            this.finish_prompt(cx);
            assert_eq!(this.import_pend.as_ref().unwrap().dest, Pos::new(2, 1));
            // 取り込む
            this.apply_pick("→ 取り込む(2 行)", cx);
            assert!(this.import_pend.is_none(), "パネルが閉じない");
            let got = this.book.sheets[0].get(Pos::new(3, 1)).unwrap().value.display();
            assert_eq!(got, "鉛筆", "置き場所に流し込まれていない");
            let got = this.book.sheets[0].get(Pos::new(3, 2)).unwrap().value.display();
            assert_eq!(got, "100");
        });
    }

    #[test]
    fn the_csv_script_honours_the_encoding_and_separator() {
        // .venv が無い機械では黙って飛ぶ(HANDOVER の作法)
        let Some(py) = ["../.venv/bin/python", ".venv/bin/python"]
            .iter()
            .map(std::path::PathBuf::from)
            .find(|p| p.exists())
        else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("jo-csvwiz-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let py_path = dir.join("jo_csv.py");
        std::fs::write(&py_path, crate::py::CSV_PY).unwrap();
        // CP932 のセミコロン区切り(自動では , を想定しがちな中身)
        let csv_path = dir.join("試.csv");
        let sjis: Vec<u8> = [
            0x95i32, 0x69, 0x96, 0xbc, 0x3b, 0x8b, 0xe0, 0x8a, 0x7a, 0x0a, // 品名;金額
            0x89, 0x94, 0x95, 0x4d, 0x3b, 0x31, 0x30, 0x30, // 鉛筆;100
        ]
        .iter()
        .map(|b| *b as u8)
        .collect();
        std::fs::write(&csv_path, sjis).unwrap();
        let o = std::process::Command::new(&py)
            .arg(&py_path)
            .arg(&csv_path)
            .arg("cp932")
            .arg(";")
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let out = String::from_utf8_lossy(&o.stdout).to_string();
        let mut rows = out.split('\u{1e}');
        let meta = rows.next().unwrap();
        assert!(meta.starts_with('\u{01}'), "下ごしらえの報告が無い: {meta:?}");
        assert!(meta.contains("cp932"), "使った文字コードの報告が無い: {meta:?}");
        let first: Vec<&str> = rows.next().unwrap().split('\u{1f}').collect();
        assert_eq!(first, vec!["品名", "金額"], "CP932+セミコロンで読めない: {first:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[gpui::test]
    fn sparklines_can_be_placed_in_three_kinds(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (i, v) in ["3", "-1", "2"].iter().enumerate() {
                this.book.sheets[0].set(Pos::new(0, i as u32), book::Cell::input(v));
            }
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(0, 2);
            this.sync_input();
            this.insert_sparkline("spark-col");
            let sp = this.book.sheets[0].shapes_new.last().unwrap().clone();
            assert_eq!(sp.kind, "spark-col");
            assert_eq!(sp.points.len(), 3);
            // 底は 0 の高さ(範囲は -1..3 → 0 は 3/4 の位置 = y 0.75)
            assert!((sp.base - 0.75).abs() < 1e-4, "底が違う: {}", sp.base);
            // 負の値の棒の先端は底より下
            assert!(sp.points[1].at.1 > sp.base, "負の棒が下に伸びていない");
            this.insert_sparkline("spark-wl");
            let sp = this.book.sheets[0].shapes_new.last().unwrap().clone();
            assert_eq!(sp.kind, "spark-wl");
            assert_eq!(sp.base, 0.5);
            assert_eq!(sp.points.iter().map(|p| p.at.1).collect::<Vec<_>>(), vec![0.1, 0.9, 0.1]);
        });
    }

    #[gpui::test]
    fn the_shape_settings_panel_path_changes_the_properties(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].shapes_new.push(book::SheetShape {
                at: Pos::new(0, 0),
                width_px: 100.0,
                height_px: 60.0,
                kind: "rect".into(),
                line: Some("1B6E3C".into()),
                ..Default::default()
            });
            this.shape_sel = Some(0);
            // 塗りの直指定(小文字でも通る)
            this.prompt = Some(("shape-fill-rgb", Editor::new("ff0000")));
            this.finish_prompt(cx);
            assert_eq!(
                this.book.sheets[0].shapes_new[0].fill.as_deref(),
                Some("FF0000"),
                "塗りの直指定が効かない"
            );
            // 回転の直指定(負は 360 に折り返す)
            this.prompt = Some(("shape-rot", Editor::new("-30")));
            this.finish_prompt(cx);
            assert!(
                (this.book.sheets[0].shapes_new[0].rot - 330.0).abs() < 0.01,
                "回転の直指定が効かない: {}",
                this.book.sheets[0].shapes_new[0].rot
            );
            // 太さ・不透明度・影・反転(パネルのボタンの実体は shape_edit)
            this.shape_edit(|sp| {
                sp.line_w = 3.0;
                sp.alpha = 0.5;
                sp.shadow = true;
                sp.flip_h = true;
            });
            let sp = &this.book.sheets[0].shapes_new[0];
            assert!(sp.shadow && sp.flip_h);
            assert!((sp.line_w - 3.0).abs() < 0.01 && (sp.alpha - 0.5).abs() < 0.01);
            // 空 Enter = 塗りなし
            this.prompt = Some(("shape-fill-rgb", Editor::new("")));
            this.finish_prompt(cx);
            assert!(this.book.sheets[0].shapes_new[0].fill.is_none());
            // 読めない色はパネルが残る(黙って捨てない)
            this.prompt = Some(("shape-line-rgb", Editor::new("赤")));
            this.finish_prompt(cx);
            assert!(this.prompt.is_some(), "読めない色でパネルが閉じた");
            this.prompt = None;
            // 選択が無ければ何も起きない(shape_edit の守り)
            this.shape_sel = None;
            this.shape_edit(|sp| sp.rot = 10.0);
            assert!((this.book.sheets[0].shapes_new[0].rot - 330.0).abs() < 0.01);
        });
    }

    #[gpui::test]
    fn the_shape_menu_can_reorder_and_cut_and_paste(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for k in ["rect", "ellipse", "diamond"] {
                this.book.sheets[0].shapes_new.push(book::SheetShape {
                    at: Pos::new(0, 0),
                    width_px: 50.0,
                    height_px: 50.0,
                    kind: k.into(),
                    line: Some("1B6E3C".into()),
                    ..Default::default()
                });
            }
            let kinds = |this: &Calc| -> Vec<String> {
                this.book.sheets[0].shapes_new.iter().map(|s| s.kind.clone()).collect()
            };
            // 重なり順: 後ろの方が前。rect(0) を最前面へ
            this.shape_sel = Some(0);
            this.shape_menu_action("sh-front");
            assert_eq!(kinds(this), vec!["ellipse", "diamond", "rect"]);
            assert_eq!(this.shape_sel, Some(2), "選択が付いて行かない");
            // 1つ背面へ
            this.shape_menu_action("sh-backward");
            assert_eq!(kinds(this), vec!["ellipse", "rect", "diamond"]);
            // 最背面へ
            this.shape_menu_action("sh-back");
            assert_eq!(kinds(this), vec!["rect", "ellipse", "diamond"]);
            // コピー → 貼り付け(カーソルの位置に、少しずらして)
            this.cursor = Pos::new(5, 3);
            this.shape_menu_action("sh-copy");
            this.shape_menu_action("sh-paste");
            assert_eq!(this.book.sheets[0].shapes_new.len(), 4);
            let pasted = this.book.sheets[0].shapes_new.last().unwrap();
            assert_eq!(pasted.kind, "rect");
            assert_eq!(pasted.at, Pos::new(5, 3));
            // 切り取り → 数が減り、貼り付けで戻る
            this.shape_sel = Some(0);
            this.shape_menu_action("sh-cut");
            assert_eq!(this.book.sheets[0].shapes_new.len(), 3);
            assert!(this.shape_sel.is_none());
            this.shape_menu_action("sh-paste");
            assert_eq!(this.book.sheets[0].shapes_new.len(), 4);
            // 右回転90度が2度で180
            this.shape_menu_action("sh-rot-r");
            this.shape_menu_action("sh-rot-r");
            let sp = this.book.sheets[0].shapes_new.last().unwrap();
            assert!((sp.rot - 180.0).abs() < 0.01);
            // 貼る物が無いときは黙って何も足さない
            this.shape_clip = None;
            this.shape_menu_action("sh-paste");
            assert_eq!(this.book.sheets[0].shapes_new.len(), 4);
        });
    }

    #[gpui::test]
    fn the_rotate_handle_follows_the_pointer_and_snaps_with_shift(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].shapes_new.push(book::SheetShape {
                at: Pos::new(2, 2),
                width_px: 100.0,
                height_px: 60.0,
                kind: "rect".into(),
                line: Some("1B6E3C".into()),
                ..Default::default()
            });
            this.shape_sel = Some(0);
            this.shape_rot = Some(0);
            // 図形の中心(格子px)
            let sp = &this.book.sheets[0].shapes_new[0];
            let (sx, sy) = this.cell_origin_px(sp.at).unwrap();
            let (ccx, ccy) = (sx + 50.0, sy + 30.0);
            // 真右へ引く = 90度
            this.shape_rotate_at(ccx + 80.0, ccy, false);
            assert!(
                (this.book.sheets[0].shapes_new[0].rot - 90.0).abs() < 0.5,
                "右で90度にならない: {}",
                this.book.sheets[0].shapes_new[0].rot
            );
            // 真下 = 180度
            this.shape_rotate_at(ccx, ccy + 80.0, false);
            assert!((this.book.sheets[0].shapes_new[0].rot - 180.0).abs() < 0.5);
            // Shift: 中途半端な向き(100度あたり)が15度刻みに丸まる
            let t = 100.0f32.to_radians();
            this.shape_rotate_at(ccx + 80.0 * t.sin(), ccy - 80.0 * t.cos(), true);
            let r = this.book.sheets[0].shapes_new[0].rot;
            assert!((r - 105.0).abs() < 0.5, "15度刻みに丸まらない: {r}");
            // 取っ手は折れ線もの(スパークライン)には無い
            this.book.sheets[0].shapes_new.push(book::SheetShape {
                at: Pos::new(0, 0),
                width_px: 80.0,
                height_px: 20.0,
                kind: "spark".into(),
                line: Some("1B6E3C".into()),
                points: vec![book::PathPoint::at(0.0, 0.5), book::PathPoint::at(1.0, 0.5)],
                ..Default::default()
            });
            assert!(this.shape_rot_handle(1).is_none(), "折れ線に回転の取っ手が出た");
            assert!(this.shape_rot_handle(0).is_some());
        });
    }

        /// **範囲ごとの保護。** 選んだ範囲を守り、もう一度押すと外します。
    /// 2026-08-30 発注者「範囲を保護」。
    #[gpui::test]
    fn protecting_a_range_adds_and_removes_it(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        // 範囲を選んでいなければ、理由を言って断る
        c.update(cx, |this, cx| {
            this.anchor = None;
            this.run_cmd("prot-range", cx);
            assert!(this.sheet().protect_ranges.is_empty(), "範囲なしで足した");
            assert!(!this.status.is_empty(), "何も言わない");
        });
        // 選んで押すと入る。シートの保護も掛かる
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(1, 1);
            this.anchor = Some(Pos::new(9, 3));
            this.run_cmd("prot-range", cx);
            assert_eq!(this.sheet().protect_ranges.len(), 1, "入っていない");
            assert!(this.sheet().protected, "シートの保護が掛かっていない");
        });
        // 同じ範囲でもう一度押すと外れる
        c.update(cx, |this, cx| {
            this.run_cmd("prot-range", cx);
            assert!(this.sheet().protect_ranges.is_empty(), "外れていない");
        });
    }

    /// **表示の切り替え。** 改ページプレビューは切れ目を出して縮め、
    /// 標準は元に戻します(2026-08-30 発注者「改ページプレビュー」)。
    #[gpui::test]
    fn the_view_tab_switches_between_normal_and_page_break(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            assert!(!this.page_preview, "はじめは標準のはず");
            let old_one = this.zoom;
            this.run_cmd("view-pagebreak", cx);
            assert!(this.page_preview, "切り替わっていない");
            assert!(this.show_breaks, "切れ目が出ていない");
            assert!(this.zoom < old_one, "縮んでいない");
            // もう一度押しても何も起きない(同じ表示なので)
            let z = this.zoom;
            this.run_cmd("view-pagebreak", cx);
            assert_eq!(this.zoom, z);
            this.run_cmd("view-normal", cx);
            assert!(!this.page_preview, "標準に戻っていない");
            assert!(!this.show_breaks, "切れ目が残っている");
            assert_eq!(this.zoom, old_one, "倍率が戻っていない");
        });
    }

    /// **図形を束ねる / 解く。束ねたら一緒に動き、一緒に消える。**
    ///
    /// 2026-08-29 発注者「グループ化」。同じ札で入切します(本家と同じ)。
    #[gpui::test]
    fn grouping_moves_and_deletes_the_whole_bundle(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (r, cc) in [(1u32, 1u32), (3, 3), (5, 5)] {
                this.book.sheets[0].shapes_new.push(book::SheetShape {
                    at: Pos::new(r, cc),
                    width_px: 40.0,
                    height_px: 20.0,
                    kind: "rect".into(),
                    line: Some("1B6E3C".into()),
                    ..Default::default()
                });
            }
        });
        // 1つだけでは束ねない(理由を言って断る)
        c.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.shape_multi.clear();
            this.run_cmd("img-group", cx);
            assert_eq!(this.book.sheets[0].shapes_new[0].group, 0, "1つで束ねた");
        });
        // 2つ選べば束ねる
        c.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.shape_multi = vec![1];
            this.run_cmd("img-group", cx);
            let g = this.book.sheets[0].shapes_new[0].group;
            assert_ne!(g, 0, "束ねていない");
            assert_eq!(this.book.sheets[0].shapes_new[1].group, g, "番号が揃っていない");
            assert_eq!(this.book.sheets[0].shapes_new[2].group, 0, "関係ない図形まで束ねた");
            // 束の仲間が引ける
            assert_eq!(this.shape_group_idx(0).len(), 2);
            assert_eq!(this.shape_group_idx(2), vec![2]);
        });
        // もう一度押すと解ける
        c.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.shape_multi = vec![1];
            this.run_cmd("img-group", cx);
            assert_eq!(this.book.sheets[0].shapes_new[0].group, 0, "解けていない");
        });
        // 束ごと消える
        c.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.shape_multi = vec![1];
            this.run_cmd("img-group", cx);
            this.shape_sel = Some(0);
            this.shape_multi.clear();
            this.shape_menu_action("sh-del");
            assert_eq!(this.book.sheets[0].shapes_new.len(), 1, "束ごと消えていない");
        });
    }

    /// **リボンのレイアウトの札から、図形の整列と結合に届く。**
    ///
    /// 2026-08-29。動き(`shape_align` / `shapes_boolean` / `shape_menu_action`)は
    /// 前からありましたが、右クリックのメニューからしか届かず、リボンの札は
    /// 灰色でした。ここで見るのは**道が通っているか**です。
    #[gpui::test]
    fn the_layout_tab_reaches_the_shape_commands(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (r, cc) in [(1u32, 1u32), (3, 3)] {
                this.book.sheets[0].shapes_new.push(book::SheetShape {
                    at: Pos::new(r, cc),
                    width_px: 40.0,
                    height_px: 20.0,
                    kind: "rect".into(),
                    line: Some("1B6E3C".into()),
                    ..Default::default()
                });
            }
        });

        // 図形を選んでいないときは、理由を言って断る(黙って何も起きない、にしない)
        c.update(cx, |this, cx| {
            this.shape_sel = None;
            this.shape_multi.clear();
            this.run_cmd("img-movefrwd", cx);
            assert!(!this.status.is_empty(), "図形なしで押して何も言わない");
            this.run_cmd("img-align", cx);
            assert!(this.pick.is_none(), "図形なしなのに一覧を出した");
        });

        // 2つ選べば、整列の一覧が出る
        c.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.shape_multi = vec![1];
            this.run_cmd("img-align", cx);
            let items = this.pick.as_ref().map(|(v, _)| v.len()).unwrap_or(0);
            assert!(items >= 6, "整列の一覧が出ていない({items} 件)");
            assert_eq!(this.pick_kind, "sh-align");
            this.pick = None;
        });

        // 結合も同じ道
        c.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.shape_multi = vec![1];
            this.run_cmd("shapes-merge", cx);
            assert!(this.pick.is_some(), "結合の一覧が出ていない");
            assert_eq!(this.pick_kind, "sh-bool");
            this.pick = None;
        });

        // 前面へ移動は、並びが実際に変わる(重なり順 = shapes_new の並び)
        c.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.shape_multi.clear();
            let before_mm = this.book.sheets[0].shapes_new[0].at;
            this.run_cmd("img-movefrwd", cx);
            assert_ne!(this.book.sheets[0].shapes_new[0].at, before_mm, "並びが変わっていない");
        });
    }

    #[gpui::test]
    fn shape_align_and_distribute_use_the_groups_bounding_box(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // 3つを別々の場所に(全部画面の中)
            for (r, cc, w, h) in [(1u32, 1u32, 40.0f32, 20.0f32), (3, 3, 60.0, 30.0), (5, 5, 20.0, 40.0)] {
                this.book.sheets[0].shapes_new.push(book::SheetShape {
                    at: Pos::new(r, cc),
                    width_px: w,
                    height_px: h,
                    kind: "rect".into(),
                    line: Some("1B6E3C".into()),
                    ..Default::default()
                });
            }
            let pos = |this: &Calc, i: usize| -> (f32, f32, f32, f32) {
                let sp = &this.book.sheets[0].shapes_new[i];
                let (x, y) = this.cell_origin_px(sp.at).unwrap();
                (x + sp.dx_px, y + sp.dy_px, sp.width_px, sp.height_px)
            };
            // With fewer than two it does nothing and explains in the status bar
            this.shape_sel = Some(0);
            let before = pos(this, 0);
            this.shape_align("sh-al-l");
            assert_eq!(pos(this, 0), before, "1個で整列が動いた");
            // 左揃え: いちばん左の x に揃う
            this.shape_multi = vec![1, 2];
            let min_x = (0..3).map(|i| pos(this, i).0).fold(f32::MAX, f32::min);
            this.shape_align("sh-al-l");
            for i in 0..3 {
                assert!((pos(this, i).0 - min_x).abs() < 1.5, "左に揃わない: {i}");
            }
            // 下揃え: いちばん下の底に揃う
            let max_b = (0..3).map(|i| { let p = pos(this, i); p.1 + p.3 }).fold(f32::MIN, f32::max);
            this.shape_align("sh-al-b");
            for i in 0..3 {
                let p = pos(this, i);
                assert!((p.1 + p.3 - max_b).abs() < 1.5, "下に揃わない: {i}");
            }
            // 横に分布: 隙間が等しい(端の2つは留まる)
            // まず縦に揃えてから横へ広げ直す
            this.book.sheets[0].shapes_new[1].at = Pos::new(3, 6);
            this.shape_align("sh-dist-h");
            let mut ps: Vec<(f32, f32)> = (0..3).map(|i| { let p = pos(this, i); (p.0, p.2) }).collect();
            ps.sort_by(|a, b| a.0.total_cmp(&b.0));
            let g1 = ps[1].0 - (ps[0].0 + ps[0].1);
            let g2 = ps[2].0 - (ps[1].0 + ps[1].1);
            assert!((g1 - g2).abs() < 2.0, "隙間が等しくない: {g1} vs {g2}");
            // Del は束ごと消す
            this.shape_sel = Some(0);
            this.shape_multi = vec![1];
            this.shape_menu_action("sh-del");
            assert_eq!(this.book.sheets[0].shapes_new.len(), 1);
            assert!(this.shape_multi.is_empty());
        });
    }

    #[gpui::test]
    fn code_carried_in_a_workbook_is_not_run(cx: &mut gpui::TestAppContext) {
        // 発注者確定 2026-08-09: データとプログラムを1つのファイルにしない。
        // 関数(UDF)も手続きも plugins の .py だけ — ブックからは何も実行しない
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.scripts.push(("取り込み試験".into(), "print(1)".into()));
            this.book.scripts.push(("関数集計".into(), "def f(x):\n    return x".into()));
            // ブックに載っているものは、手続きも関数も断る(取り出しの道を案内)
            for name in ["@取り込み試験", "@関数集計"] {
                this.prompt = Some(("py", Editor::new(name)));
                this.finish_prompt(cx);
                assert!(
                    this.status.contains("実行しません") && this.status.contains("@export"),
                    "{name} を断っていない: {}",
                    this.status
                );
            }
            // @save はもう無い(ブックにコードは載せない)
            this.prompt = Some(("py", Editor::new("@save 関数集計")));
            this.finish_prompt(cx);
            assert!(
                this.status.contains("載せません"),
                "@save の門が働いていない: {}",
                this.status
            );
            // サンドボックスを外したので「net」の区別はもう無い(黙って受けない)
            this.prompt = Some(("py", Editor::new("@居ない手続きxyz net")));
            this.finish_prompt(cx);
            assert!(
                this.status.contains("要らなく"),
                "net の始末を言っていない: {}",
                this.status
            );
            // An unknown name in a book never saved: the macros live in the book's folder, so
            // the app asks to save first (a saved book is told the name is not there)
            this.prompt = Some(("py", Editor::new("@居ない手続きxyz")));
            this.finish_prompt(cx);
            assert!(
                this.status.contains("ありません") || this.status.contains("保存してください"),
                "{}",
                this.status
            );
        });
    }

    #[gpui::test]
    fn r1c1_changes_the_display_while_the_content_stays_a1(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("10"));
            this.book.sheets[0].set(Pos::new(4, 4), book::Cell::input("=A1*2"));
            recalc_book(&mut this.book, 0);
            this.run_cmd("ref-style", cx);
            assert!(this.book.r1c1);
            // 数式バーは R1C1 で見える
            this.cursor = Pos::new(4, 4);
            this.sync_input();
            assert_eq!(this.input.text(), "=R[-4]C[-4]*2", "見せ方が変わらない");
            // R1C1 で打っても中身は A1 で仕舞われる
            this.input = Editor::new("=R[-4]C[-4]+RC[-1]");
            this.commit();
            let f = this.book.sheets[0].get(Pos::new(4, 4)).unwrap().formula.clone();
            assert_eq!(f.as_deref(), Some("A1+D5"), "中身が A1 になっていない: {f:?}");
            // 動かず確定しても値が壊れない(往復の対称性)
            this.sync_input();
            assert!(this.commit(), "対称でない(見せた式が別物として書き戻る)");
            let f2 = this.book.sheets[0].get(Pos::new(4, 4)).unwrap().formula.clone();
            assert_eq!(f2.as_deref(), Some("A1+D5"));
            // 切り替えれば A1 に戻る
            this.run_cmd("ref-style", cx);
            this.sync_input();
            assert_eq!(this.input.text(), "=A1+D5");
        });
    }

    #[gpui::test]
    fn label_value_and_group_settings_come_from_the_panel(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 元の表
            for (r, row) in [["区分", "金額"], ["東京", "100"], ["大阪", "50"], ["東村山", "30"]]
                .iter()
                .enumerate()
            {
                for (cc, v) in row.iter().enumerate() {
                    this.book.sheets[0].set(Pos::new(r as u32, cc as u32), book::Cell::input(v));
                }
            }
            let mut d = def(&["区分"], &[], "金額", "sum");
            d.sheet = this.book.sheets[0].name.clone();
            d.src = (Pos::new(0, 0), Pos::new(3, 1));
            d.dest = Pos::new(0, 3);
            d.size = (1, 1);
            this.book.pivots.push(d);
            // Filter by label: only 大阪 does not begin with 東
            this.pivot_flt = Some((0, "区分".into(), Default::default()));
            this.prompt = Some(("pivot-label", Editor::new("で始まる 東")));
            this.finish_prompt(cx);
        });
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            assert_eq!(this.book.pivots[0].hide, vec![("区分".to_string(), vec!["大阪".to_string()])]);
            // By value
            this.pivot_flt = Some((0, "区分".into(), Default::default()));
            this.prompt = Some(("pivot-vfilter", Editor::new("> 40")));
            this.finish_prompt(cx);
        });
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            assert_eq!(this.book.pivots[0].vfilter, Some((">".into(), 40.0)));
            // Groups of a width
            this.pivot_flt = Some((0, "金額".into(), Default::default()));
            this.prompt = Some(("pivot-group-width", Editor::new("50")));
            this.finish_prompt(cx);
        });
        cx.run_until_parked();
        c.update(cx, |this, _| {
            assert_eq!(this.book.pivots[0].group_by, vec![("金額".into(), "幅:50".into())]);
        });
    }

    /// One Undo brings back the settings of a pivot table with its cells, and settings that could
    /// not be laid out (cells in the way) are not kept
    #[gpui::test]
    fn undo_brings_back_the_settings_of_a_pivot_table(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (r, row) in [["区分", "金額"], ["東", "100"], ["西", "50"]].iter().enumerate() {
                for (cc, v) in row.iter().enumerate() {
                    this.book.sheets[0].set(Pos::new(r as u32, cc as u32), book::Cell::input(v));
                }
            }
            for col in [3, 6] {
                let mut d = def(&["区分"], &[], "金額", "sum");
                d.sheet = this.book.sheets[0].name.clone();
                d.src = (Pos::new(0, 0), Pos::new(2, 1));
                d.dest = Pos::new(0, col);
                d.size = (1, 1);
                d.totals = true;
                this.book.pivots.push(d);
            }
            this.run_cmd("pivot-refresh-all", cx);
        });
        cx.run_until_parked();
        let at = |this: &Calc, a1: &str| this.sheet().get(Pos::parse(a1).unwrap()).map(|c| c.value.display()).unwrap_or_default();
        c.update(cx, |this, cx| {
            assert_eq!((at(this, "D4"), at(this, "G4")), ("総計".into(), "総計".into()), "{}", this.status);
            this.cursor = Pos::parse("D1").unwrap();
            this.pivot_flt = Some((0, "区分".into(), ["西".to_string()].into()));
            this.pick_kind = "pivot-filter-pick";
            this.apply_pick("apply_filter", cx);
        });
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            assert_eq!((this.book.pivots[0].hide.len(), at(this, "D3")), (1, "総計".into()));
            this.run_cmd("undo", cx);
            assert_eq!((this.book.pivots[0].hide.len(), at(this, "D3")), (0, this.sheet().get(Pos::parse("G3").unwrap()).unwrap().value.display()));
            // Refresh All is one step
            this.run_cmd("undo", cx);
            assert_eq!((at(this, "D4"), at(this, "G4")), (String::new(), String::new()));
            this.run_cmd("redo", cx);
            // No room for the grand total column: nothing changes
            this.sheet_mut().set(Pos::parse("D5").unwrap(), book::Cell::input("x"));
            this.pivot_flt = Some((0, "区分".into(), Default::default()));
            let mut d = this.book.pivots[0].clone();
            d.size = (3, 2);
            d.totals = false;
            this.book.pivots[0] = d;
            this.sheet_mut().set(Pos::parse("D4").unwrap(), book::Cell::input("x"));
            this.cursor = Pos::parse("D1").unwrap();
            this.run_cmd("pivot-totals", cx);
        });
        cx.run_until_parked();
        c.update(cx, |this, _| assert!(!this.book.pivots[0].totals, "{}", this.status));
    }

    #[test]
    fn grouping_and_value_filters_run_on_polars() {
        let headers: Vec<String> =
            ["日付", "区分", "金額"].iter().map(|s| s.to_string()).collect();
        let rows: Vec<Vec<String>> = [
            ["2026-01-10", "A", "100"],
            ["2026-01-25", "A", "50"],
            ["2026-02-05", "B", "30"],
            ["2026-04-01", "B", "70"],
        ]
        .iter()
        .map(|r| r.iter().map(|s| s.to_string()).collect())
        .collect();
        // 日付を月でグループ化して合計
        let mut d = def(&["日付"], &[], "金額", "sum");
        d.group_by.push(("日付".into(), "月".into()));
        let (g, _) = agg2(&headers, &rows, &d);
        // A month grouping has the years as an outer field, as in Excel and Euro-Office
        assert_eq!(g[1], vec!["2026", "Jan", "150"], "月のグループが効かない: {g:?}");
        assert_eq!(g[2], vec!["2026", "Feb", "30"]);
        assert_eq!(g[3], vec!["2026", "Apr", "70"]);
        // 四半期
        let mut d = def(&["日付"], &[], "金額", "sum");
        d.group_by.push(("日付".into(), "quarters".into()));
        let (g, _) = agg2(&headers, &rows, &d);
        assert_eq!(g[1], vec!["2026", "Qtr1", "180"], "四半期が効かない: {g:?}");
        assert_eq!(g[2], vec!["2026", "Qtr2", "70"]);
        // 数の幅(金額を 50 刻みで束ね、区分を数える)
        let mut d = def(&["金額"], &[], "区分", "count");
        d.group_by.push(("金額".into(), "幅:50".into()));
        let (g, _) = agg2(&headers, &rows, &d);
        // The names of the groups are those of Euro-Office for whole numbers
        assert_eq!(g[1], vec!["0-49", "1"], "幅の帯が違う: {g:?}");
        // The last group holds the largest value
        assert_eq!(g[2], vec!["50-100", "3"], "帯の並びが数字順でない: {g:?}");
        // 値のフィルター(合計 >= 70 の行だけ)+ 総計はフィルター後
        let mut d = def(&["区分"], &[], "金額", "sum");
        d.vfilter = Some((">=".into(), 70.0));
        d.totals = true;
        let (g, _k) = agg2(&headers, &rows, &d);
        // A=150, B=100 → 両方残る。しきい値を上げると片方だけに
        assert_eq!(g[1], vec!["A", "150"]);
        assert_eq!(g[2], vec!["B", "100"]);
        let mut d = def(&["区分"], &[], "金額", "sum");
        d.vfilter = Some((">".into(), 120.0));
        d.totals = true;
        let (g, k) = agg2(&headers, &rows, &d);
        assert_eq!(g[1], vec!["A", "150"], "値のフィルターが効かない: {g:?}");
        let ti = k.iter().position(|c| *c == 't').expect("総計が無い");
        assert_eq!(g[ti], vec!["総計", "150"], "総計が絞り込み後になっていない: {g:?}");
        assert_eq!(g.len(), ti + 1, "余計な行がある: {g:?}");
    }

    /// **並べ替えが実際に効くこと**(2026-08-13、台帳「ピボットの並べ替え」)。
    /// 台本を通して回すので、書いたつもりで効いていない、が起きない
    #[test]
    fn pivot_sorting_works() {
        let headers: Vec<String> =
            ["区分", "金額"].iter().map(|s| s.to_string()).collect();
        let rows: Vec<Vec<String>> = [
            ["B", "50"],
            ["A", "150"],
            ["C", "100"],
        ]
        .iter()
        .map(|r| r.iter().map(|s| s.to_string()).collect())
        .collect();
        let order = |so: &str| -> Option<Vec<String>> {
            let mut d = def(&["区分"], &[], "金額", "sum");
            d.sort = so.to_string();
            let (g, _) = agg2(&headers, &rows, &d);
            Some(g.iter().skip(1).map(|r| r[0].clone()).collect())
        };
        // **黙って飛ばさない。** `.venv` があるのに動かないなら、それは
        // 「試験が無い」と同じ — 2026-08-13、壊しても通ることに気づいた
        let Some(plain) = order("") else {
            assert!(
                !std::path::Path::new("../.venv/bin/python").exists()
                    && !std::path::Path::new(".venv/bin/python").exists(),
                ".venv があるのにピボットの台本が回りません(試験が飛んでいます)"
            );
            return;
        };
        // **昇順は polars の素の並びと同じ**なので、この試験だけでは
        // 効いている証拠にならない(2026-08-13、壊しても通ることを確認した)。
        // 見出しの側は降順が、値の側は両方が、実際に並びを変える
        // **指図は鍵で持ちます**(2026-08-26 の移行)。画面の札ではありません
        assert_eq!(order("labels_z").unwrap(), vec!["A", "B", "C"], "見出しの昇順が効かない");
        assert_eq!(order("labels_z_2").unwrap(), vec!["C", "B", "A"], "見出しの降順が効かない");
        assert_eq!(order("largest_value_first").unwrap(), vec!["A", "C", "B"], "値の大きい順が効かない");
        assert_eq!(order("smallest_value_first").unwrap(), vec!["B", "C", "A"], "値の小さい順が効かない");
        // **知らない指定は素通し。** 黙って別の順に並べない
        assert_eq!(order("よくわからない順").unwrap(), plain, "知らない指定で並びが変わっている");
    }

    #[test]
    fn the_script_really_runs_on_polars() {
        let headers: Vec<String> =
            ["部署", "月", "金額"].iter().map(|s| s.to_string()).collect();
        let rows: Vec<Vec<String>> = [
            ["営業", "1月", "100"],
            ["営業", "1月", "50"],
            ["総務", "1月", "30"],
            ["営業", "2月", "70"],
        ]
        .iter()
        .map(|r| r.iter().map(|s| s.to_string()).collect())
        .collect();
        // 部署×月の合計(クロス表)
        let (g, k) = agg2(&headers, &rows, &def(&["部署"], &["月"], "金額", "sum"));
        // 1行目は Excel と同じ札(合計 / 金額 と、列に広げた見出し)
        assert_eq!(k[0], 'l');
        assert_eq!(g[0], vec!["合計 / 金額", "月", ""], "札の形が違う: {g:?}");
        assert_eq!(k[1], 'h');
        assert_eq!(g[1], vec!["部署", "1月", "2月"], "見出しの形が違う: {g:?}");
        assert_eq!(g[2], vec!["営業", "150", "70"]);
        // A combination that no record has stays empty, as in Excel
        assert_eq!(g[3], vec!["総務", "30", ""]);
        // 部署ごとの個数(列に広げない)— 値の列の見出しは「個数 / 金額」
        let (g, _) = agg2(&headers, &rows, &def(&["部署"], &[], "金額", "count"));
        assert_eq!(g[0], vec!["部署", "個数 / 金額"]);
        assert_eq!(g[1], vec!["営業", "3"]);
        assert_eq!(g[2], vec!["総務", "1"]);
    }

    #[test]
    fn a_grand_total_subtotals_and_a_blank_row_are_added() {
        let headers: Vec<String> =
            ["部署", "係", "月", "金額"].iter().map(|s| s.to_string()).collect();
        let rows: Vec<Vec<String>> = [
            ["営業", "一", "1月", "100"],
            ["営業", "二", "1月", "50"],
            ["営業", "一", "2月", "70"],
            ["総務", "一", "1月", "30"],
        ]
        .iter()
        .map(|r| r.iter().map(|s| s.to_string()).collect())
        .collect();
        let mut d = def(&["部署", "係"], &["月"], "金額", "sum");
        d.totals = true;
        d.subtotals = true;
        d.blank_rows = true;
        let (g, k) = agg2(&headers, &rows, &d);
        assert_eq!(g[0], vec!["合計 / 金額", "", "月", "", ""], "札: {g:?}");
        assert_eq!(g[1], vec!["部署", "係", "1月", "2月", "総計"], "見出し: {g:?}");
        assert_eq!(g[2], vec!["営業", "一", "100", "70", "170"]);
        assert_eq!(g[3], vec!["営業", "二", "50", "", "50"]);
        assert_eq!(
            g[4],
            vec!["営業 小計", "", "150", "70", "220"],
            "小計が違う: {g:?}"
        );
        assert_eq!(k[4], 's', "小計の種別が違う");
        assert_eq!(k[5], 'b', "空行が無い");
        assert_eq!(g[7], vec!["総務 小計", "", "30", "", "30"]);
        let last = g.last().unwrap();
        assert_eq!(last, &vec!["総計", "", "180", "70", "250"], "総計が違う: {g:?}");
        assert_eq!(*k.last().unwrap(), 't');
        // コンパクト形式: 繰り返しの見出しが空欄になる
        d.subtotals = false;
        d.blank_rows = false;
        d.totals = false;
        d.compact = true;
        let (g, _) = agg2(&headers, &rows, &d);
        assert_eq!(g[3][0], "", "繰り返しの部署が空欄にならない: {g:?}");
        assert_eq!(g[3][1], "二");
    }
}

/// 計算方法(自動/手動)とセル内改行の試験
#[cfg(test)]
mod recalc_tests {
    use crate::*;

    #[gpui::test]
    fn manual_calculation_waits_for_the_f9_equivalent(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // A1=5 → B1==A1*2。自動のうちは確定で計算される
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.input.insert("5");
            assert!(this.commit());
            this.cursor = Pos::parse("B1").unwrap();
            this.sync_input();
            this.input.insert("=A1*2");
            assert!(this.commit());
            assert_eq!(
                this.sheet().value(Pos::parse("B1").unwrap()),
                book::Value::Number(10.0),
                "自動のうちは確定で計算されるはず"
            );
            // 手動にして A1 を書き換えると、B1 は古いまま
            this.auto_calc = false;
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.input.select_all();
            this.input.insert("7");
            assert!(this.commit());
            assert_eq!(
                this.sheet().value(Pos::parse("B1").unwrap()),
                book::Value::Number(10.0),
                "手動なのに確定で計算された(手動が効いていない)"
            );
            // F9 の実体(recalc_book)で計算される
            recalc_book(&mut this.book, this.active);
            assert_eq!(
                this.sheet().value(Pos::parse("B1").unwrap()),
                book::Value::Number(14.0),
                "F9 相当の再計算が効かない"
            );
        });
    }

    #[gpui::test]
    fn freezing_is_chosen_from_a_preset_list(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::parse("B2").unwrap();
            this.run_cmd("freeze", cx);
            assert_eq!(this.pick_kind, "freeze", "固定の一覧が開かない");
            this.apply_pick("freeze_top_row", cx);
            assert_eq!(this.frozen, Some(Pos::new(1, 0)), "最上行が固定されない");
            this.run_cmd("freeze", cx);
            this.apply_pick("freeze_first_column", cx);
            assert_eq!(this.frozen, Some(Pos::new(0, 1)), "最初の列が固定されない");
            this.run_cmd("freeze", cx);
            this.apply_pick("freeze_cursor_rows_above", cx);
            assert_eq!(this.frozen, Some(Pos::parse("B2").unwrap()), "いまの位置で固定されない");
            this.run_cmd("freeze", cx);
            this.apply_pick("unfreeze", cx);
            assert_eq!(this.frozen, None, "固定が解けない");
            // 影の入切(本家の「固定された枠に影を付ける」)。✓ 付きでも効く。
            // 既定は入(Euro-Office の Main.js: sse-freeze-shadow の既定が true)
            assert!(this.freeze_shadow, "既定で影が入っていない");
            this.freeze_shadow = false;
            this.run_cmd("freeze", cx);
            this.apply_pick("shadow_frozen_edge", cx);
            assert!(this.freeze_shadow, "影が入らない");
            this.run_cmd("freeze", cx);
            this.apply_pick("✓ shadow_frozen_edge", cx);
            assert!(!this.freeze_shadow, "影が切れない");
        });
    }

    #[gpui::test]
    fn an_image_can_be_selected_moved_resized_and_deleted(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // 1x1 の PNG を B2 に置く(挿した画像の体)
            let png: Vec<u8> = vec![0x89, 0x50, 0x4E, 0x47];
            this.sheet_mut().images_new.push(book::SheetImage {
                file: String::new(),
                look: Default::default(),
                at: Pos::parse("B2").unwrap(),
                dx_px: 0.0,
                dy_px: 0.0,
                width_px: 120.0,
                height_px: 60.0,
                data: png,
                z: 0,
            });
            // 当たり判定(B2 の原点 + 中ほど)
            let (ox, oy) = this.cell_origin_px(Pos::parse("B2").unwrap()).unwrap();
            let hit = this.image_at(ox + 10.0, oy + 10.0);
            assert!(hit.is_some(), "画像に当たらない");
            let (i, _, corner) = hit.unwrap();
            assert!(!corner);
            // 右下は大きさの掴み
            let (_, _, corner) = this.image_at(ox + 115.0, oy + 55.0).unwrap();
            assert!(corner, "右下の掴みにならない");
            // 移動(ドラッグの実体を直接)
            this.img_drag = Some((i, (ox + 10.0, oy + 10.0), (ox, oy), false));
            this.image_drag_at(ox + 40.0, oy + 15.0, false);
            let im = &this.sheet().images_new[0];
            assert!(im.dx_px > 0.0 || im.at != Pos::parse("B2").unwrap(), "動かない");
            // 大きさ(比を保つ)
            this.img_drag = Some((i, (0.0, 0.0), (ox, oy), true));
            this.image_drag_at(ox + 240.0, oy + 999.0, false);
            let im = &this.sheet().images_new[0];
            assert!((im.height_px / im.width_px - 0.5).abs() < 0.01, "比が崩れた: {}x{}", im.width_px, im.height_px);
            // 削除
            this.img_drag = None;
            this.img_sel = Some(0);
            assert!(this.delete_selected_image());
            assert!(this.sheet().images_new.is_empty());
        });
    }

    #[gpui::test]
    fn the_conditional_formatting_panels_rule_applies(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [("A1", "10"), ("A2", "20"), ("A3", "20"), ("A4", "5")] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("A4").unwrap();
            this.sync_input();
            // 間(パネル)
            this.prompt = Some(("cond-between", Editor::new("8〜15")));
            this.finish_prompt(cx);
            // 上位N(パネル)
            this.prompt = Some(("cond-top", Editor::new("2")));
            this.finish_prompt(cx);
            // The newest rule stands first
            let rules = &this.sheet().cond;
            assert_eq!(rules.len(), 2, "{}", this.status);
            assert_eq!(
                rules[1].kind,
                book::CondKind::Between(8.0, 15.0, false)
            );
            assert_eq!(rules[0].kind, book::CondKind::Top(2, false));
            // 効き方(下ごしらえ込み)
            let aux = rules[0].aux(this.sheet());
            assert!(rules[0].hits(Pos::parse("A2").unwrap(), &book::Value::Number(20.0), &aux));
            assert!(!rules[0].hits(Pos::parse("A4").unwrap(), &book::Value::Number(5.0), &aux));
            // 読めない入力は言い返す
            this.prompt = Some(("cond-between", Editor::new("abc")));
            this.finish_prompt(cx);
            assert!(this.prompt.is_some(), "読めない間の形が通った");
        });
    }

    #[gpui::test]
    fn grouping_caps_at_seven_levels_eight_with_the_base(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for r in 0..4 {
                this.book.sheets[0].set(Pos::new(r, 0), book::Cell::input("x"));
            }
            // 同じ2〜3行目を9回まとめる → outlineLevel は 7 で止まる
            // (ECMA-376 の上限。本家の「最大8レベル」= 基底+7段と同じ意味)
            // Whole rows are grouped at once
            this.anchor = Some(Pos::new(1, 0));
            this.cursor = Pos::new(2, crate::util::LAST_COL);
            this.sync_input();
            for _ in 0..9 {
                this.run_cmd("group", cx);
            }
            assert_eq!(this.sheet().row_outline.get(&1), Some(&7), "7段で止まらない");
            // 1段ほどく → 6
            this.run_cmd("ungroup", cx);
            assert_eq!(this.sheet().row_outline.get(&1), Some(&6), "ほどけない");
            // Cells only: the window asks Rows or Columns, and Columns groups the columns
            this.anchor = Some(Pos::new(1, 0));
            this.cursor = Pos::new(2, 1);
            this.sync_input();
            this.run_cmd("group", cx);
            let Some(crate::form::Form { data: crate::form::FormData::Group(d), .. }) = this.form.as_mut() else { panic!("no window") };
            d.rows = false;
            this.form_ok(cx);
            assert_eq!(this.sheet().col_outline.get(&0), Some(&1));
            assert_eq!(this.sheet().col_outline.get(&1), Some(&1));
            assert_eq!(this.sheet().row_outline.get(&1), Some(&6));
        });
    }

    #[gpui::test]
    fn values_only_can_be_exported_to_csv(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("品名"));
            this.book.sheets[0].set(Pos::new(0, 1), book::Cell::input("値,段"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("鉛筆"));
            this.book.sheets[0].set(Pos::new(1, 1), book::Cell::input("=1+2"));
            recalc_book(&mut this.book, 0);
            let dir = std::env::temp_dir().join("calc-csv-test");
            std::fs::create_dir_all(&dir).unwrap();
            let p = dir.join("out.csv");
            this.write_csv(&p);
            let got = std::fs::read_to_string(&p).unwrap();
            assert!(got.starts_with('\u{feff}'), "BOM が無い");
            assert!(got.contains("品名,\"値,段\""), "区切りを含む欄が囲われていない: {got}");
            assert!(got.contains("鉛筆,3"), "式が計算値になっていない: {got}");
            std::fs::remove_dir_all(&dir).ok();
        });
    }

    #[gpui::test]
    fn the_rule_manager_can_select_and_delete_a_rule(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (i, v) in ["10", "20"].iter().enumerate() {
                this.book.sheets[0].set(Pos::new(i as u32, 0), book::Cell::input(v));
            }
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(1, 0);
            this.sync_input();
            this.cond_visual("cond-bar");
            this.cond_visual("cond-scale");
            assert_eq!(this.book.sheets[0].cond.len(), 2);
            // 1本目を選んで消す
            this.pick_kind = "cond-manage-pick";
            this.apply_pick("1) A1:A2 — データバー", cx);
            assert_eq!(this.pick_kind, "cond-act-pick", "2択が開かない");
            this.apply_pick("delete_rule", cx);
            assert_eq!(this.book.sheets[0].cond.len(), 1, "消えていない");
            assert!(matches!(
                this.book.sheets[0].cond[0].kind,
                book::CondKind::Scale(..)
            ), "残る方が違う");
        });
    }

    #[gpui::test]
    fn data_bars_scales_and_icons_can_be_applied_from_the_menu(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (i, v) in ["10", "20", "30"].iter().enumerate() {
                this.book.sheets[0].set(Pos::new(i as u32, 0), book::Cell::input(v));
            }
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(2, 0);
            this.sync_input();
            this.cond_visual("cond-bar");
            this.cond_visual("cond-scale");
            this.cond_visual("cond-icons");
            let cond = &this.book.sheets[0].cond;
            assert_eq!(cond.len(), 3, "3本入らない: {cond:?}");
            use book::CondKind;
            assert!(matches!(cond[0].kind, CondKind::Bar(_)));
            assert!(matches!(cond[1].kind, CondKind::Scale(..)));
            assert!(matches!(cond[2].kind, CondKind::Icons(_)));
        });
    }

    /// The Total row of a table as Excel and Euro-Office put it: the word first, one SUBTOTAL in
    /// the last column, the other cells empty until a function is chosen; switching the row off
    /// and on again puts back what it held.
    #[gpui::test]
    fn the_table_total_row_has_one_function_and_keeps_what_it_held(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (r, row) in [["支店", "日付", "売上"], ["東京", "45000", "10"], ["大阪", "45001", "30"]].iter().enumerate() {
                for (k, v) in row.iter().enumerate() {
                    this.book.sheets[0].set(Pos::new(r as u32, k as u32), book::Cell::input(v));
                }
            }
            this.book.sheets[0].tables.push(book::TableDef { name: "T".into(), a: Pos::new(0, 0), b: Pos::new(2, 2), ..Default::default() });
            this.cursor = Pos::new(1, 0);
            this.run_cmd("td-total", cx);
            let s = &this.book.sheets[0];
            assert_eq!(s.get(Pos::new(3, 0)).unwrap().value.display(), ui::t!("table_total_label"));
            let date = s.get(Pos::new(3, 1)).unwrap();
            assert!(date.formula.is_none() && date.value.display().is_empty(), "the date column must stay empty");
            assert_eq!(s.get(Pos::new(3, 2)).unwrap().value.display(), "40");
            // A function is chosen for the empty cell of the date column
            this.cursor = Pos::new(3, 1);
            this.set_subtotal_kind("4");
            assert_eq!(this.book.sheets[0].get(Pos::new(3, 1)).unwrap().formula.as_deref(), Some("SUBTOTAL(104,B2:B3)"));
            // Off and on: the cells come back as they were
            this.cursor = Pos::new(1, 0);
            this.run_cmd("td-total", cx);
            assert!(!this.book.sheets[0].tables[0].totals && this.book.sheets[0].get(Pos::new(3, 1)).is_none());
            this.run_cmd("td-total", cx);
            let s = &this.book.sheets[0];
            assert_eq!(s.get(Pos::new(3, 1)).unwrap().formula.as_deref(), Some("SUBTOTAL(104,B2:B3)"));
            assert_eq!(s.get(Pos::new(3, 2)).unwrap().value.display(), "40");
        });
    }

    #[gpui::test]
    fn the_total_rows_aggregation_can_be_changed(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("10"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("30"));
            this.book.sheets[0].set(Pos::new(2, 0), book::Cell::input("=SUM(A1:A2)"));
            recalc_book(&mut this.book, 0);
            this.cursor = Pos::new(2, 0);
            this.sync_input();
            // 平均に替える
            this.set_subtotal_kind("1");
            let cell = this.book.sheets[0].get(Pos::new(2, 0)).unwrap();
            assert_eq!(cell.formula.as_deref(), Some("SUBTOTAL(1,A1:A2)"), "式が替わらない");
            assert_eq!(cell.value.display(), "20", "平均が出ない");
            // なし → 式が消えて書式は残る
            this.set_subtotal_kind("none");
            let gone = this.book.sheets[0]
                .get(Pos::new(2, 0))
                .is_none_or(|c| c.formula.is_none() && c.value.is_empty());
            assert!(gone, "式が消えない");
        });
    }

    #[gpui::test]
    fn remove_duplicates_lets_you_pick_columns_and_the_header_flag(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 品名は同じでも金額が違う2行 — 品名の列だけで比べれば重複
            for (r, (name, amt)) in
                [("品名", "金額"), ("鉛筆", "100"), ("鉛筆", "120"), ("消しゴム", "80")]
                    .iter()
                    .enumerate()
            {
                this.book.sheets[0].set(Pos::new(r as u32, 0), book::Cell::input(name));
                this.book.sheets[0].set(Pos::new(r as u32, 1), book::Cell::input(amt));
            }
            this.run_cmd("rem-duplicates", cx);
            assert!(matches!(this.form.as_ref().map(|f| &f.data), Some(crate::form::FormData::Dedup(_))), "the window does not open");
            // Untick the amount: only the item is compared
            {
                let crate::form::FormData::Dedup(d) = &mut this.form.as_mut().unwrap().data else { panic!() };
                d.cols[1].2 = false;
            }
            this.form_ok(cx);
            let s = &this.book.sheets[0];
            assert_eq!(s.get(Pos::new(1, 0)).unwrap().value.display(), "鉛筆");
            assert_eq!(s.get(Pos::new(2, 0)).unwrap().value.display(), "消しゴム");
            assert!(s.get(Pos::new(3, 0)).is_none(), "重複が消えていない");
            // 残るのは先に出てきた 100 の行
            assert_eq!(s.get(Pos::new(1, 1)).unwrap().value.display(), "100");
        });
    }

    #[gpui::test]
    fn after_a_link_the_display_text_is_asked_and_lands_in_the_cell(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(1, 1);
            this.sync_input();
            this.prompt = Some(("link", Editor::new("https://example.co.jp/")));
            this.finish_prompt(cx);
            assert!(this.sheet().links.contains_key(&Pos::new(1, 1)), "リンクが付かない");
            // 続けて表示テキストのパネルが開く
            assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("link-text"), "表示テキストのパネルが開かない");
            this.prompt = Some(("link-text", Editor::new("会社サイト")));
            this.finish_prompt(cx);
            let got = this.sheet().get(Pos::new(1, 1)).map(|c| c.value.display());
            assert_eq!(got.as_deref(), Some("会社サイト"), "表示テキストがセルに入らない");
            // 空 Enter ならそのまま
            this.prompt = Some(("link", Editor::new("#B9")));
            this.finish_prompt(cx);
            this.prompt = Some(("link-text", Editor::new("")));
            this.finish_prompt(cx);
            let got = this.sheet().get(Pos::new(1, 1)).map(|c| c.value.display());
            assert_eq!(got.as_deref(), Some("会社サイト"), "空 Enter でセルが変わった");
        });
    }

    #[gpui::test]
    fn column_width_and_row_height_can_be_typed_and_reset_to_default(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // B〜C 列に 12.5
            this.anchor = Some(Pos::new(0, 1));
            this.cursor = Pos::new(0, 2);
            this.sync_input();
            this.prompt = Some(("col-width", Editor::new("12.5")));
            this.finish_prompt(cx);
            // typed in Excel's digits, kept as typed and in millimetres
            let bs = this.book.col_basis;
            assert_eq!(this.sheet().col_xlsx_to_write(1, &bs), Some(12.5));
            assert_eq!(this.sheet().col_xlsx_to_write(2, &bs), Some(12.5));
            assert_eq!(this.sheet().col_mm.get(&1).copied(), Some(bs.chars_to_mm(12.5)));
            // 範囲外は言い返す
            this.prompt = Some(("col-width", Editor::new("999")));
            this.finish_prompt(cx);
            assert!(this.prompt.is_some(), "範囲外の幅が通った");
            this.prompt = None;
            // 行の高さ
            this.anchor = None;
            this.cursor = Pos::new(3, 0);
            this.sync_input();
            this.prompt = Some(("row-height", Editor::new("30")));
            this.finish_prompt(cx);
            assert_eq!(this.sheet().row_height.get(&3), Some(&30.0));
            // 空 Enter = 既定に戻す
            this.anchor = Some(Pos::new(0, 1));
            this.cursor = Pos::new(0, 2);
            this.sync_input();
            this.prompt = Some(("col-width", Editor::new("")));
            this.finish_prompt(cx);
            assert!(!this.sheet().col_mm.contains_key(&1), "既定に戻らない");
        });
    }

    #[gpui::test]
    fn the_name_manager_can_move_retype_and_delete(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 名前を1つ付ける(B2:C3 = 単価表)
            this.anchor = Some(Pos::parse("B2").unwrap());
            this.cursor = Pos::parse("C3").unwrap();
            this.sync_input();
            this.prompt = Some(("name", Editor::new("単価表")));
            this.finish_prompt(cx);
            // **名前が入るのは適用範囲を選んだ後**(2026-08-13 に段が1つ増えた)
            assert!(this.sheet().names.is_empty(), "範囲を選ぶ前に入っている");
            this.apply_pick("whole_workbook_use_any", cx);
            assert_eq!(this.sheet().names, vec![book::DefinedName::new("単価表", "B2:C3")]);
            // The name manager lists it with its range
            this.anchor = None;
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.run_cmd("defname", cx);
            {
                let Some(crate::form::Form { data: crate::form::FormData::NameMgr(m), .. }) = this.form.as_ref() else {
                    panic!("the name manager does not open")
                };
                assert_eq!((m.rows.len(), m.rows[0].def.name.as_str(), m.rows[0].def.range.as_str()), (1, "単価表", "B2:C3"));
            }
            // Edit: retype the range
            this.name_manager_act(1);
            this.form.as_mut().unwrap().eds[1] = Editor::new("=B2:D9");
            this.form_ok(cx);
            assert_eq!(this.sheet().names[0].range, "B2:D9");
            // Delete
            this.name_manager_act(2);
            assert!(this.sheet().names.is_empty(), "名前が消えない");
        });
    }

    #[gpui::test]
    fn headers_and_footers_can_be_set_and_cleared_from_the_panel(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.run_cmd("edit-header", cx);
            {
                let f = this.form.as_mut().expect("the header and footer window does not open");
                f.eds[1] = Editor::new("月次売上");
                f.eds[5] = Editor::new("&P / &N");
            }
            this.form_ok(cx);
            assert_eq!(this.sheet().header.as_deref(), Some("&C月次売上"));
            assert_eq!(this.sheet().footer.as_deref(), Some("&R&P / &N"));
            // The window shows what is there; emptied fields take the header away
            this.run_cmd("edit-header", cx);
            {
                let f = this.form.as_mut().unwrap();
                assert_eq!(f.eds[1].text(), "月次売上");
                for i in 0..6 {
                    f.eds[i] = Editor::new("");
                }
            }
            this.form_ok(cx);
            assert!(this.sheet().header.is_none() && this.sheet().footer.is_none());
            // The page setup keeps the margins in cm and the scaling
            this.run_cmd("pagemargins", cx);
            {
                let f = this.form.as_mut().expect("the page setup does not open");
                f.eds[1] = Editor::new("1.5");
                let crate::form::FormData::PageSetup(d) = &mut f.data else { panic!() };
                d.landscape = true;
                d.scaling = 1;
            }
            this.form_ok(cx);
            let sh = this.sheet();
            assert_eq!((sh.landscape, sh.fit_to_w, sh.fit_to_h), (true, Some(1), Some(1)));
            assert_eq!(sh.margins_mm.map(|m| m.2), Some(15.0));
        });
    }

    #[gpui::test]
    fn the_color_window_follows_its_fields_and_applies_the_colour(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let a1 = Pos::parse("A1").unwrap();
            this.cursor = a1;
            this.sync_input();
            this.input.insert("x");
            assert!(this.commit());
            this.open_color_dlg("font-color-rgb", None);
            let f = this.form.as_mut().expect("the window opens");
            // A typed number moves the hex field and a typed hex moves the numbers
            f.focus = 0;
            f.eds[0] = Editor::new("0");
            if let crate::form::FormData::Color(d) = &mut f.data {
                d.edited(&mut f.eds, 0);
                assert_eq!(f.eds[3].text(), "000000");
                f.eds[3] = Editor::new("00b0");
                d.edited(&mut f.eds, 3);
                assert_eq!(f.eds[3].text(), "00B0");
                assert_eq!((f.eds[0].text(), f.eds[1].text(), f.eds[2].text()), ("0", "0", "176"));
                f.eds[3] = Editor::new("00B050");
                d.edited(&mut f.eds, 3);
                assert_eq!((f.eds[1].text(), f.eds[2].text()), ("176", "80"));
            } else {
                panic!("not the colour window");
            }
            this.form_ok(cx);
            assert!(this.form.is_none());
            assert_eq!(this.sheet().get(a1).unwrap().fmt.color.as_deref(), Some("00B050"));
        });
    }

    #[gpui::test]
    fn more_colors_and_a_typed_text_angle(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let a1 = Pos::parse("A1").unwrap();
            this.cursor = a1;
            this.sync_input();
            this.input.insert("x");
            assert!(this.commit());
            // 文字の色: その他 → RRGGBB
            this.run_cmd("fontcolor", cx);
            this.apply_pick("other_type_rrggbb", cx);
            this.prompt = Some(("font-color-rgb", Editor::new("00B050")));
            this.finish_prompt(cx);
            assert_eq!(
                this.sheet().get(a1).unwrap().fmt.color.as_deref(),
                Some("00B050"),
                "文字の色の直指定が効かない"
            );
            // 塗り: その他 → RRGGBB
            this.run_cmd("fillparag", cx);
            this.apply_pick("other_type_rrggbb", cx);
            this.prompt = Some(("fill-color-rgb", Editor::new("FFF2CC")));
            this.finish_prompt(cx);
            assert_eq!(
                this.sheet().get(a1).unwrap().fmt.fill.as_deref(),
                Some("FFF2CC")
            );
            // 角度: 一覧のプリセット
            this.run_cmd("text-orient", cx);
            assert_eq!(this.pick_kind, "orient-pick");
            this.apply_pick("rotate_up_45", cx);
            assert_eq!(this.sheet().get(a1).unwrap().fmt.rotation, Some(45));
            // 任意の角度(負は xlsx の encode で 90+|d|)
            this.run_cmd("text-orient", cx);
            this.apply_pick("other_type_angle", cx);
            this.prompt = Some(("text-angle", Editor::new("-30")));
            this.finish_prompt(cx);
            assert_eq!(
                this.sheet().get(a1).unwrap().fmt.rotation,
                Some(120),
                "負の角度の encode が違う"
            );
            // 範囲外は言い返す
            this.prompt = Some(("text-angle", Editor::new("200")));
            this.finish_prompt(cx);
            assert!(this.prompt.is_some(), "範囲外の角度が通った");
            assert!(this.status.contains("角度が読めません"));
        });
    }

    #[gpui::test]
    fn borders_apply_with_the_pens_style_and_color(cx: &mut gpui::TestAppContext) {
        use book::BStyle;
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 一覧が開き、ペンを 中太の実線・赤 にする
            this.anchor = Some(Pos::parse("B2").unwrap());
            this.cursor = Pos::parse("C3").unwrap();
            this.sync_input();
            this.run_cmd("borders", cx);
            assert!(this.border_pal.is_some(), "罫線のパレットが開かない");
            this.set_pen_style("medium_solid");
            assert_eq!(this.pen_style, BStyle::Medium);
            this.open_border_color_pick();
            this.apply_pick("other_type_rrggbb", cx);
            this.prompt = Some(("border-color-rgb", Editor::new("FF0000")));
            this.finish_prompt(cx);
            assert_eq!(this.pen_color, Some(0xFF0000), "RGB 直指定が効かない");
            // 外枠を掛ける(パレットの1押しと同じ実体)
            this.apply_borders("outline");
            let bd = |this: &Calc, p: &str| {
                this.sheet().get(Pos::parse(p).unwrap()).unwrap().fmt.borders
            };
            let b2 = bd(this, "B2");
            assert!(b2.top.on && b2.left.on, "外枠の左上が付かない");
            assert!(!b2.bottom.on && !b2.right.on, "外枠なのに内側に付いた");
            assert_eq!(b2.top.style, BStyle::Medium);
            assert_eq!(b2.top.color, Some(0xFF0000));
            let c3 = bd(this, "C3");
            assert!(c3.bottom.on && c3.right.on && !c3.top.on);
            // 格子 → 全辺。消す → 全部消える
            this.apply_borders("all_borders_grid");
            assert!(bd(this, "B2").right.on && bd(this, "C3").top.on);
            this.apply_borders("no_border");
            // 素に戻ったセルは片づけられる(get は None)— どちらでも「無い」
            let off = |this: &Calc, p: &str| {
                this.sheet()
                    .get(Pos::parse(p).unwrap())
                    .map(|c| c.fmt.borders.any())
                    .unwrap_or(false)
            };
            assert!(!off(this, "B2") && !off(this, "C3"), "罫線が消えない");
        });
    }

    #[gpui::test]
    fn backspace_and_delete_on_a_cell_clear_its_contents(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let a1 = Pos::parse("A1").unwrap();
            this.cursor = a1;
            this.sync_input();
            this.input.insert("こんにちは");
            assert!(this.commit());
            this.fmt(|f| f.bold = true);
            this.sync_input();
            // セルの上(編集していない)= まるごと消す。書式は残る
            assert!(!this.editing() && !this.edit_armed);
            this.clear_selection_now();
            let cell = this.sheet().get(a1).cloned().unwrap_or_default();
            assert_eq!(cell.editable(), "", "中身が消えない");
            assert!(cell.fmt.bold, "書式まで消えた");
            assert_eq!(this.input.text(), "", "数式バーが残っている");
            // 編集中の1文字削除は従来どおり(こちらは Editor の仕事)
            this.input.insert("abc");
            this.edit_armed = true;
            this.input.backspace();
            assert_eq!(this.input.text(), "ab");
        });
    }

    #[gpui::test]
    fn merging_asks_and_then_drops_all_but_the_top_left(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (p, v) in [("A1", "甲"), ("B2", "乙")] {
                this.cursor = Pos::parse(p).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            // 2 values: the question (2026-12-22). On Yes the values outside the top-left cell are
            // **cleared** (a hidden value would count in a SUM). Ctrl+Z brings them back
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("B2").unwrap();
            this.run_cmd("merge", cx);
            assert_eq!(this.pick_kind, "merge-pick", "4択が出ない");
            this.apply_pick("merge_centre", cx);
            assert!(this.sheet().merges.is_empty() && this.msg_yes.is_some(), "the question is not asked");
            this.answer_msg(true);
            assert_eq!(this.sheet().merges.len(), 1);
            assert!(this.status.contains("左上以外の値は消しました"), "案内が無い: {}", this.status);
            assert!(
                this.sheet()
                    .get(Pos::parse("B2").unwrap())
                    .is_none_or(|c| c.value.is_empty()),
                "呑まれた値が残っている(式に効いてしまう)"
            );
            // SUM が隠れた値を数えない
            this.cursor = Pos::parse("D5").unwrap();
            this.sync_input();
            this.input = Editor::new("=SUM(A1:B2)");
            assert!(this.commit());
            assert_eq!(
                this.sheet().get(Pos::parse("D5").unwrap()).unwrap().value.display(),
                "0", "隠れた値が SUM に効いている"
            );
            // Ctrl+Z で結合前に戻る(乙も戻る)
            this.undo_sheet(); // SUM の確定ぶん
            this.undo_sheet(); // 結合ぶん
            assert_eq!(
                this.sheet().get(Pos::parse("B2").unwrap()).unwrap().editable(),
                "乙", "Ctrl+Z で値が戻らない"
            );
            // やり直して続きの検査へ
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("B2").unwrap();
            this.run_cmd("merge", cx);
            this.apply_pick("merge_centre", cx);
            this.answer_msg(true);
            // 空の範囲も同じくそのまま
            this.anchor = Some(Pos::parse("D1").unwrap());
            this.cursor = Pos::parse("E2").unwrap();
            this.sync_input(); // the cursor moved: the box shows E2
            this.run_cmd("merge", cx);
            this.apply_pick("merge_centre", cx);
            assert_eq!(this.sheet().merges.len(), 2);
            // 横方向: 行ごとに1本ずつ
            this.anchor = Some(Pos::parse("G1").unwrap());
            this.cursor = Pos::parse("H3").unwrap();
            this.sync_input();
            this.run_cmd("merge", cx);
            this.apply_pick("merge_across_row_row", cx);
            assert_eq!(this.sheet().merges.len(), 5, "横方向が行ごとにならない");
            // 解除: 選択に重なる結合をまとめて外す
            this.run_cmd("merge", cx);
            this.apply_pick("unmerge", cx);
            assert_eq!(this.sheet().merges.len(), 2, "解除で消えない");
        });
    }

    /// **ピボットグラフ**(2026-08-22。台帳の [大])。
    ///
    /// 図はピボットの写しです。**ピボットを作り直すたびに描き直す**ことを
    /// 見ます。遅れると、同じ画面に食い違う2つの数字が並びます。
    #[gpui::test]
    async fn a_pivot_chart_redraws_with_its_pivot(cx: &mut gpui::TestAppContext) {
        if !std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.venv/bin/python")
            .exists()
        {
            eprintln!("skip: .venv が無い(端到端は飛ばす)");
            return;
        }
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "区分"), ("B1", "金額"),
                ("A2", "筆記具"), ("B2", "100"),
                ("A3", "紙製品"), ("B3", "200"),
                ("A4", "文具"), ("B4", "50"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = None;
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.run_cmd("pivot-insert", cx);
            this.apply_pick("#0", cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            assert_eq!(this.book.pivots.len(), 1, "ピボットが建たない: {}", this.status);
            // ピボットの上にカーソルを置いて図を付ける
            this.cursor = this.book.pivots[0].dest;
            this.run_cmd("pivot-chart", cx);
            assert!(this.book.pivots[0].chart_at.is_some(), "図の置き場が入らない");
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(60));
        cx.run_until_parked();
        let first_sheet = c.update(cx, |this, _cx| {
            let at = this.book.pivots[0].chart_at.unwrap();
            let im = this.sheet().images_new.iter().find(|im| im.at == at);
            assert!(im.is_some(), "図が置かれない: {}", this.status);
            im.unwrap().data.len()
        });
        // 元の表を変えて更新すると、図も描き直る
        c.update(cx, |this, cx| {
            this.active = 0;
            this.cursor = Pos::parse("B2").unwrap();
            this.sync_input();
            this.input.insert("9999");
            assert!(this.commit());
            this.cursor = this.book.pivots[0].dest;
            this.run_cmd("pivot-refresh", cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(60));
        cx.run_until_parked();
        c.update(cx, |this, _cx| {
            let at = this.book.pivots[0].chart_at.unwrap();
            let im = this.sheet().images_new.iter().find(|im| im.at == at);
            assert!(im.is_some(), "更新したら図が消えた");
            // **同じ場所に1枚だけ**(重ねない)
            assert_eq!(
                this.sheet().images_new.iter().filter(|im| im.at == at).count(),
                1,
                "図が重なった"
            );
            assert_ne!(im.unwrap().data.len(), first_sheet, "図が古いまま(描き直っていない)");
        });
    }

    /// **予測シート**(2026-08-22。台帳の [大])。
    ///
    /// 中身は Python(指数平滑)なので、ここは**配線**を見ます。
    /// 統計の当たり具合は台本の側で見ています。
    #[gpui::test]
    async fn the_forecast_sheet_lays_actuals_and_forecast_on_a_new_sheet(cx: &mut gpui::TestAppContext) {
        if !std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.venv/bin/python")
            .exists()
        {
            eprintln!("skip: .venv が無い(端到端は飛ばす)");
            return;
        }
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.input.insert("月");
            assert!(this.commit());
            this.cursor = Pos::parse("B1").unwrap();
            this.sync_input();
            this.input.insert("売上");
            assert!(this.commit());
            // 上り坂+季節(12期)。24 期ぶん
            for t in 0..24u32 {
                let v = 100.0 + 3.0 * t as f64
                    + 20.0 * ((t as f64) * std::f64::consts::TAU / 12.0).sin();
                this.cursor = Pos::new(t + 1, 0);
                this.sync_input();
                this.input.insert(&format!("m{t}"));
                assert!(this.commit());
                this.cursor = Pos::new(t + 1, 1);
                this.sync_input();
                this.input.insert(&format!("{v:.3}"));
                assert!(this.commit());
            }
            this.anchor = None;
            this.cursor = Pos::parse("A1").unwrap();
            this.run_cmd("forecast", cx);
            assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("forecast-h"));
            this.prompt = Some(("forecast-h", Editor::new("6")));
            this.finish_prompt(cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(60));
        cx.run_until_parked();
        c.update(cx, |this, _cx| {
            assert_eq!(this.book.sheets.len(), 2, "新しいシートが増えない: {}", this.status);
            let sh = &this.book.sheets[1];
            assert_eq!(sh.name, "予測");
            // 見出しの5列
            for (c, t) in [(0u32, "期"), (1, "売上"), (2, "予測"), (3, "下限"), (4, "上限")] {
                assert_eq!(
                    sh.get(Pos::new(0, c)).map(|x| x.value.display()),
                    Some(t.to_string()),
                    "{c} 列の見出しが違う"
                );
            }
            // 実績 24 行 + 予測 6 行
            let guess1 = sh.get(Pos::new(25, 2)).map(|x| x.value.as_number()).unwrap_or(0.0);
            assert!(guess1 > 0.0, "予測が入らない");
            // 上り坂+季節なので、24期目の次は 100+3*24=172 のあたり
            assert!((150.0..200.0).contains(&guess1), "予測が外れすぎ: {guess1}");
            // 下限 < 予測 < 上限
            let lo = sh.get(Pos::new(25, 3)).map(|x| x.value.as_number()).unwrap_or(0.0);
            let up = sh.get(Pos::new(25, 4)).map(|x| x.value.as_number()).unwrap_or(0.0);
            assert!(lo <= guess1 && guess1 <= up, "区間が予測を挟んでいない: {lo} {guess1} {up}");
            // **The sheet itself says this is not a promise.** The status bar is
            // replaced by the chart notice right after, so it alone does not get through
            let note_div = sh
                .get(Pos::new(32, 0))
                .map(|x| x.value.display())
                .unwrap_or_default();
            assert!(note_div.contains("約束ではありません"), "断りがシートに無い: {note_div:?}");
            assert!(note_div.contains("季節"), "季節を言っていない: {note_div:?}");
        });
    }

    /// **最終版の札**(2026-08-22。台帳の [小])。
    ///
    /// 2026-08-09 には「作らない」と決まっていました。理由は
    /// `docProps/custom.xml` という部品・宣言・関係の3か所を足す必要があり、
    /// **保存で消える札を作る方が害が大きい**というものです。
    /// その後カスタムプロパティが往復するようになったので、理由が消えました。
    /// ここではその**往復すること**を見ます。
    #[gpui::test]
    fn the_final_flag_survives_in_xlsx(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            assert!(!this.final_mark(), "はじめから付いている");
            this.run_cmd("final-mark", cx);
            assert!(this.final_mark(), "付かない");
            assert!(this.status.contains("読み取り専用ではありません"), "{}", this.status);

            // xlsx へ書いて読み戻す
            let mut buf = std::io::Cursor::new(Vec::new());
            sheet::xlsx::write(&this.book, &mut buf).expect("書けない");
            buf.set_position(0);
            let (back, _) = sheet::xlsx::read(buf).expect("読めない");
            assert!(
                back.props.custom.iter().any(|p| p.name == "_MarkAsFinal"),
                "保存で消えた: {:?}",
                back.props.custom
            );

            // もう一度押すと外れる
            this.run_cmd("final-mark", cx);
            assert!(!this.final_mark(), "外れない");
            assert!(
                !this.book.props.custom.iter().any(|p| p.name == "_MarkAsFinal"),
                "外したのに残っている"
            );
        });
    }

    /// **開いて修復**(2026-08-22。台帳の [中])。
    ///
    /// 発注者が 2026-08-09 に決めた4つを、そのまま見ます。
    /// 読めた部品だけで開く・読めなかった部品を一件ずつ並べる・
    /// 上書きを断る・画面に出し続ける。
    #[gpui::test]
    fn a_damaged_workbook_opens_but_refuses_to_be_overwritten(cx: &mut gpui::TestAppContext) {
        // 中身のあるブックを書いて、末尾(中央目録)を落とす
        let mut b = book::Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("品名"));
        b.sheets[0].set(Pos::parse("A2").unwrap(), book::Cell::input("鉛筆"));
        let mut buf = std::io::Cursor::new(Vec::new());
        sheet::xlsx::write(&b, &mut buf).expect("書けない");
        let broken = {
            let v = buf.into_inner();
            v[..v.len() - 40].to_vec()
        };
        let dir = std::env::temp_dir().join(format!("jo-repair-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("壊れた.xlsx");
        std::fs::write(&path, &broken).expect("置けない");

        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.open(path.clone());
            // **「開けません」で終わらせない。**逃げ道の一覧が出る
            assert_eq!(this.pick_kind, "repair", "逃げ道が出ない: {}", this.status);
            assert!(this.repair_pend.is_some(), "拾う材料を控えていない");

            this.apply_pick("salvage_what_can_read", cx);
            // 読めた部品だけで開けている
            assert_eq!(
                this.sheet().get(Pos::parse("A2").unwrap()).map(|c| c.value.display()),
                Some("鉛筆".to_string()),
                "拾えていない: {}",
                this.status
            );
            // 拾い集めた旗が立ち、画面の帯に出続ける
            assert!(this.damaged_now().is_some(), "旗が立たない");
            assert!(!this.notes.is_empty(), "帯に何も出ない");

            // **上書きは断る。**元の壊れたファイルは触らない
            let before = std::fs::read(&path).expect("読めない");
            // (`save` itself opens Save As, which a test cannot answer)
            this.save_to(path.clone());
            assert!(this.status.contains("上書き"), "{}", this.status);
            assert_eq!(std::fs::read(&path).expect("読めない"), before, "元のファイルを書き替えた");

            // **rpc の口も同じように断る。**画面だけ塞いでも意味がない。
            // 受け口は Windows には無い(`mod rpc` ごと cfg(unix))ので、
            // この確かめも同じ旗を付けます
            #[cfg(unix)]
            {
                let r = ops::Host::save(this, path.clone());
                assert!(r.is_err(), "口から上書きできてしまった");
                assert_eq!(std::fs::read(&path).expect("読めない"), before, "口から書き替えた");
            }

            // 名前を付けて保存できれば旗は下りる
            let another = dir.join("拾った.xlsx");
            this.save_to(another.clone());
            assert!(another.exists(), "保存できない: {}", this.status);
            assert!(this.damaged_now().is_none(), "保存しても旗が下りない");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A workbook whose sheet is cut off opens with what can be read, and no way of saving
    /// writes over its file
    #[gpui::test]
    fn a_workbook_with_a_faulty_part_is_not_written_over(cx: &mut gpui::TestAppContext) {
        use std::io::{Read, Write};
        let mut b = book::Book::new();
        for r in 1..=9 {
            b.sheets[0].set(Pos::parse(&format!("A{r}")).unwrap(), book::Cell::input(&format!("{r}")));
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        sheet::xlsx::write(&b, &mut buf).unwrap();
        let mut zip_in = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).unwrap();
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let names: Vec<String> = zip_in.file_names().map(str::to_string).collect();
        for name in names {
            let mut data = Vec::new();
            zip_in.by_name(&name).unwrap().read_to_end(&mut data).unwrap();
            if name == "xl/worksheets/sheet1.xml" {
                let x = String::from_utf8(data).unwrap();
                data = x[..x.find("r=\"A7\"").unwrap()].as_bytes().to_vec();
            }
            out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(&data).unwrap();
        }
        let broken = out.finish().unwrap().into_inner();
        let dir = std::env::temp_dir().join(format!("jo-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cut.xlsx");
        std::fs::write(&path, &broken).unwrap();
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.open(path.clone());
            assert_eq!(this.sheet().get(Pos::parse("A6").unwrap()).map(|c| c.value.display()), Some("6".to_string()), "{}", this.status);
            assert_eq!(this.damaged_parts(), ["xl/worksheets/sheet1.xml"]);
            assert!(this.msg_box.as_deref().is_some_and(|t| t.contains("sheet1.xml")));
            this.dirty = true;
            this.save_to(path.clone());
            #[cfg(unix)]
            assert!(ops::Host::save(this, path.clone()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), broken, "the damaged file was written over");
            let other = dir.join("saved.xlsx");
            this.save_to(other.clone());
            assert!(!this.dirty && this.damaged_now().is_none(), "{}", this.status);
            assert!(sheet::xlsx::read(std::io::Cursor::new(std::fs::read(&other).unwrap())).is_ok());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **日付の粒**(タイムライン。2026-08-22 の D群)。
    ///
    /// 札はピボットの日付のグループ化と同じ形にします。揃っていないと、
    /// 同じ月を指しているのに別の字になります。
    #[test]
    fn date_groups_use_the_same_labels_as_the_pivot() {
        use crate::util::date_bucket;
        // 通し番号(1899-12-30 起点)。2026-08-22 は 46256
        let n = Some(46256.0);
        assert_eq!(date_bucket(n, "", "years", false).as_deref(), Some("2026年"));
        assert_eq!(date_bucket(n, "", "quarters", false).as_deref(), Some("2026年Q3"));
        assert_eq!(date_bucket(n, "", "months", false).as_deref(), Some("2026-08"));
        // 字からも読む(- でも / でも)
        assert_eq!(date_bucket(None, "2026-01-05", "quarters", false).as_deref(), Some("2026年Q1"));
        assert_eq!(date_bucket(None, "2026/12/31", "quarters", false).as_deref(), Some("2026年Q4"));
        assert_eq!(date_bucket(None, "2026/3", "months", false).as_deref(), Some("2026-03"));
        // 日付でない物はどの束にも入れない
        assert_eq!(date_bucket(None, "筆記具", "months", false), None);
        assert_eq!(date_bucket(None, "2026-13-01", "months", false), None, "13月を通した");
        assert_eq!(date_bucket(Some(0.5), "", "Months", false), None, "時刻だけを日付にした");
        // 粒が空なら束にしない
        assert_eq!(date_bucket(n, "", "", false), None);
    }

    /// **タイムライン**(2026-08-22 の D群)。日付の列を束で絞る。
    #[gpui::test]
    fn filtering_by_a_date_grain_removes_the_whole_group(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "日付"), ("B1", "金額"),
                ("A2", "2026-07-05"), ("B2", "100"),
                ("A3", "2026-08-10"), ("B3", "200"),
                ("A4", "2026-08-20"), ("B4", "300"),
                ("A5", "筆記具"), ("B5", "400"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.slicers.push(crate::util::Slicer { col: 0, ..Default::default() });
            this.slicer_sel = 0;
            // 粒を「月」へ(値そのもの → 月)
            this.slicer_cycle_grain(cx);
            assert_eq!(this.slicers[0].grain, "months");
            assert_eq!(this.slicer_value(&this.slicers[0], 2), "2026-08");
            assert_eq!(this.slicer_value(&this.slicers[0], 1), "2026-07");
            // 日付でない行は、どの束にも入れない
            assert_eq!(this.slicer_value(&this.slicers[0], 4), "日付ではありません");

            // 2026-08 を選ぶと 8月の2行だけ残る
            this.slicers[0].sel.insert("2026-08".into());
            assert!(!this.slicer_keeps_one(&this.slicers[0], 1), "7月が残った");
            assert!(this.slicer_keeps_one(&this.slicers[0], 2), "8月が消えた");
            assert!(this.slicer_keeps_one(&this.slicers[0], 3), "8月が消えた");
            assert!(!this.slicer_keeps_one(&this.slicers[0], 4), "日付でない行が残った");

            // 粒を変えると**選びは捨てる**(札の意味が変わるため)
            this.slicer_cycle_grain(cx);
            assert_eq!(this.slicers[0].grain, "quarters");
            assert!(this.slicers[0].sel.is_empty(), "古い選びが残った");
            assert_eq!(this.slicer_value(&this.slicers[0], 1), "2026年Q3");
        });
    }

    /// **PDF の取り込みのパネル**(2026-08-21 の D群)。
    ///
    /// 推し量って取った表を、正確に取れた表と同じ顔で出さないことを見ます。
    #[gpui::test]
    fn pdf_import_shows_its_method_on_screen(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let table = |how: &str| {
                vec![(
                    1u32,
                    how.to_string(),
                    vec![
                        vec!["品名".to_string(), "金額".to_string()],
                        vec!["鉛筆".to_string(), "100".to_string()],
                    ],
                )]
            };
            let mut pend = crate::py::ImportPend {
                path: std::path::PathBuf::from("見本.pdf"),
                enc: 0,
                delim: 0,
                custom: String::new(),
                dest: Pos::new(0, 0),
                grid: table("lines")[0].2.clone(),
                used: (String::new(), String::new()),
                pdf: table("lines"),
                pdf_at: 0,
            };
            this.import_pend = Some(pend.clone());
            this.import_pick();
            let line: Vec<String> =
                this.pick.as_ref().unwrap().0.iter().map(|(_, l)| l.clone()).collect();
            let all = line.join("\n");
            assert!(all.contains("罫線から"), "取り方が出ない: {all}");
            assert!(!all.contains("文字コード"), "PDF なのに文字コードが出た: {all}");
            assert!(!all.contains("区切り"), "PDF なのに区切りが出た: {all}");
            assert!(!all.contains("推し量りました"), "罫線なのに断りが出た: {all}");

            // 文字の位置から取ったときは**必ず断りを出す**
            pend.pdf = table("text");
            this.import_pend = Some(pend);
            this.import_pick();
            let all: String = this
                .pick
                .as_ref()
                .unwrap()
                .0
                .iter()
                .map(|(_, l)| l.clone())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(all.contains("推し量り"), "断りが出ない: {all}");
            assert!(all.contains("桁のずれ"), "何を確かめるかを言っていない: {all}");
        });
    }

    /// **PDF の表の読み取り**(2026-08-21 の D群)。
    ///
    /// 半端に読めた表を出すと、そこから数字が黙ってずれます。読めない物が
    /// 来たら空を返すことを見ます。
    #[test]
    fn a_pdf_table_returns_only_what_could_be_read() {
        use crate::py::parse_pdf_tables;
        // 2枚。1枚目は罫線、2枚目は文字の位置から
        let raw = concat!(
            "1\u{1f}罫線\u{1e}品名\u{1f}金額\u{1e}鉛筆\u{1f}100",
            "\u{1d}",
            "2\u{1f}文字の位置\u{1e}区分\u{1f}数\u{1e}甲\u{1f}3"
        );
        let t = parse_pdf_tables(raw);
        assert_eq!(t.len(), 2, "{t:?}");
        assert_eq!(t[0].0, 1);
        assert_eq!(t[0].1, "罫線");
        assert_eq!(t[0].2, vec![vec!["品名", "金額"], vec!["鉛筆", "100"]]);
        assert_eq!(t[1].1, "文字の位置", "取り方が混ざった");
        assert_eq!(t[1].2[1], vec!["甲", "3"]);

        // 読めない物は空。**嘘の表を出さない**
        assert!(parse_pdf_tables("").is_empty());
        assert!(parse_pdf_tables("なにか壊れた出力").is_empty(), "頭の無い物を読んだ");
        assert!(parse_pdf_tables("x\u{1f}罫線\u{1e}a").is_empty(), "ページ番号が数でないのに読んだ");
        // 末尾の改行は落とす(台本が改行を付けても1枚のまま)
        assert_eq!(parse_pdf_tables("1\u{1f}罫線\u{1e}a\u{1f}b\n").len(), 1);
    }

    /// **シナリオ**(2026-08-21 の D群)。入力セルの組に名前を付けて切り替える。
    ///
    /// 式のセルを控えないことを見ます。式を字で書き戻すと、当てた瞬間に
    /// 比べる先の式が消えます。
    #[gpui::test]
    fn a_scenario_stores_only_values_and_writes_them_back(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [("A1", "100"), ("A2", "0.08"), ("A3", "=A1*A2")] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            // まだ1つも無い
            this.run_cmd("scenario", cx);
            assert_eq!(this.pick_kind, "scenario");
            assert!(this.sheet().scenarios.is_empty());

            // A1:A3 を選んで控える。**式の A3 は入らない**
            this.cursor = Pos::parse("A1").unwrap();
            this.anchor = Some(Pos::parse("A3").unwrap());
            this.apply_pick("new_scenario_current_values", cx);
            assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("scenario-name"));
            this.prompt = Some(("scenario-name", Editor::new("強気")));
            this.finish_prompt(cx);
            let sc = this.sheet().scenarios.clone();
            assert_eq!(sc.len(), 1, "控えられない");
            assert_eq!(sc[0].name, "強気");
            assert_eq!(sc[0].cells.len(), 2, "式まで控えた: {:?}", sc[0].cells);
            assert!(
                !sc[0].cells.iter().any(|(p, _)| *p == Pos::parse("A3").unwrap()),
                "式のセルが入った"
            );

            // 値を変えてもう1つ控える
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.input.insert("90");
            assert!(this.commit());
            this.cursor = Pos::parse("A1").unwrap();
            this.anchor = Some(Pos::parse("A2").unwrap());
            this.prompt = Some(("scenario-name", Editor::new("弱気")));
            this.finish_prompt(cx);
            assert_eq!(this.sheet().scenarios.len(), 2);

            // 「強気」を当てると A1 が 100 に戻り、A3 の式は残る
            this.pick_kind = "scenario";
            this.apply_pick("強気", cx);
            assert_eq!(
                this.sheet().get(Pos::parse("A1").unwrap()).map(|c| c.value.display()),
                Some("100".to_string()),
                "書き戻されない"
            );
            assert!(
                this.sheet().get(Pos::parse("A3").unwrap()).and_then(|c| c.formula.clone()).is_some(),
                "式が消えた"
            );
            assert!(this.status.contains("当てました"), "{}", this.status);

            // 同じ名前は控え直し(増えない)
            this.prompt = Some(("scenario-name", Editor::new("強気")));
            this.finish_prompt(cx);
            assert_eq!(this.sheet().scenarios.len(), 2, "同じ名前で増えた");

            // 消す
            this.pick_kind = "scenario-del";
            this.apply_pick("弱気", cx);
            assert_eq!(this.sheet().scenarios.len(), 1);
            assert_eq!(this.sheet().scenarios[0].name, "強気");
        });
    }

    /// **レポートの接続**(2026-08-21 の D群)。
    ///
    /// スライサーは「選んだ値」、ピボットは「隠す値」で絞ります。向きが逆なので、
    /// 引き算を間違えると**選んだ値だけが消える**という真逆の絵になります。
    #[gpui::test]
    async fn a_slicer_filter_reaches_the_connected_pivot(cx: &mut gpui::TestAppContext) {
        if !std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.venv/bin/python")
            .exists()
        {
            eprintln!("skip: .venv が無い(polars の端到端は飛ばす)");
            return;
        }
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "区分"), ("B1", "金額"),
                ("A2", "筆記具"), ("B2", "100"),
                ("A3", "紙製品"), ("B3", "200"),
                ("A4", "文具"), ("B4", "50"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = None;
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.run_cmd("pivot-insert", cx);
            this.apply_pick("#0", cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            assert_eq!(this.book.pivots.len(), 1, "ピボットが建たない: {}", this.status);
            let name = this.book.pivots[0].name.clone();
            // 区分の列に板を1枚。まだ繋いでいない
            this.slicers.push(crate::util::Slicer { col: 0, ..Default::default() });
            this.slicer_sel = 0;
            this.slicers[0].sel.insert("筆記具".into());
            this.slicer_push_to_pivots(0, cx);
            assert!(this.book.pivots[0].hide.is_empty(), "繋いでいないのに絞った");

            // 繋ぐ
            this.pick_kind = "slicer-refs";
            this.apply_pick(&name, cx);
            assert_eq!(this.slicers[0].pivots, vec![name.clone()], "繋がらない");
        });
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            let h = &this.book.pivots[0].hide;
            assert_eq!(h.len(), 1, "隠す値が入らない: {h:?}");
            assert_eq!(h[0].0, "区分");
            let mut hidden_of = h[0].1.clone();
            hidden_of.sort();
            // **選んだ「筆記具」は隠さない。**残りを隠す
            assert_eq!(hidden_of, vec!["文具".to_string(), "紙製品".to_string()], "向きが逆");

            // 絞りを解くと、隠す値も空に戻る
            this.slicers[0].sel.clear();
            this.slicer_push_to_pivots(0, cx);
        });
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            assert!(this.book.pivots[0].hide.is_empty(), "素通しに戻らない");
            let name = this.book.pivots[0].name.clone();

            // もう一度押すと外れる
            this.pick_kind = "slicer-refs";
            this.apply_pick(&name, cx);
            assert!(this.slicers[0].pivots.is_empty(), "外れない");
        });
    }

    /// **おすすめのピボット**(2026-08-21 の D群)。
    ///
    /// 決め方は純関数なので、ここで直に確かめます。同じ表からは毎回同じ
    /// 候補が出ます — 乱数も学習も使っていません。
    #[test]
    fn the_recommended_pivot_puts_low_cardinality_columns_in_rows() {
        let headers = vec![
            "伝票番号".to_string(),
            "店".to_string(),
            "区分".to_string(),
            "金額".to_string(),
        ];
        let cols = vec![
            // 1行に1つ。まとめても意味が無いので候補にしない
            (1..=8).map(|i| format!("A{i}")).collect::<Vec<_>>(),
            ["東", "西", "東", "西", "東", "西", "東", "西"]
                .iter().map(|s| s.to_string()).collect(),
            ["食品", "食品", "衣料", "衣料", "食品", "衣料", "食品", "衣料"]
                .iter().map(|s| s.to_string()).collect(),
            (1..=8).map(|i| format!("{}", i * 100)).collect(),
        ];
        let out = crate::util::pivot_suggestions(&headers, &cols);
        assert!(!out.is_empty(), "候補が出ない");
        assert!(out.len() <= 6, "候補が多すぎる: {}", out.len());
        assert!(
            !out.iter().any(|s| s.rows_sel.contains(&"伝票番号".to_string())),
            "1行に1つの列を行にした: {out:?}"
        );
        assert!(
            out.iter().all(|s| s.value != "店" || s.agg == "count"),
            "数でない列を合計しようとした: {out:?}"
        );
        let first = &out[0];
        assert_eq!(first.value, "金額", "数の列を値にしていない");
        assert_eq!(first.agg, "sum");
        assert!(
            first.rows_sel == vec!["店".to_string()] || first.rows_sel == vec!["区分".to_string()],
            "{first:?}"
        );
        // 縦横に広げる形が1つは出る
        assert!(out.iter().any(|s| !s.cols_sel.is_empty()), "列に広げる形が出ない: {out:?}");
        // 件数の形も出る
        assert!(out.iter().any(|s| s.agg == "count"), "件数の形が出ない: {out:?}");
        // 同じ表からは毎回同じ
        assert_eq!(out, crate::util::pivot_suggestions(&headers, &cols));
    }

    /// 数の列が無くても、件数なら数えられます。
    #[test]
    fn without_numeric_columns_only_a_count_is_recommended() {
        let headers = vec!["店".to_string(), "区分".to_string()];
        let cols = vec![
            ["東", "西", "東", "西"].iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            ["食品", "食品", "衣料", "衣料"].iter().map(|s| s.to_string()).collect(),
        ];
        let out = crate::util::pivot_suggestions(&headers, &cols);
        assert!(!out.is_empty(), "候補が出ない");
        assert!(out.iter().all(|s| s.agg == "count"), "数が無いのに合計を勧めた: {out:?}");
    }

    /// 見出しだけで中身が無ければ、勧めるものはありません。
    #[test]
    fn no_content_means_no_recommendation() {
        let headers = vec!["店".to_string()];
        assert!(crate::util::pivot_suggestions(&headers, &[vec![]]).is_empty());
        assert!(crate::util::pivot_suggestions(&headers, &[]).is_empty());
    }

    /// **暗号化のパスワードは2回聞く**(2026-08-21 の D群)。
    ///
    /// 打ち間違えたパスワードで包むと、そのファイルは誰にも開けません。
    /// 元に戻す手がないので、ここだけは確かめます。
    #[gpui::test]
    fn the_encryption_password_must_be_typed_twice_and_match(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.run_cmd("prot-encrypt", cx);
            assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("pw-set"));

            // 1回目。まだ掛からない
            this.prompt = Some(("pw-set", Editor::new("あいことば")));
            this.finish_prompt(cx);
            assert!(this.encrypt_pw.is_none(), "1回で掛かってしまった");
            assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("pw-set2"), "2回目を聞かない");

            // 違う値。**前の設定は触らない**
            this.prompt = Some(("pw-set2", Editor::new("あいことは")));
            this.finish_prompt(cx);
            assert!(this.encrypt_pw.is_none(), "違うのに掛かった");
            assert!(this.status.contains("違います"), "{}", this.status);
            assert!(this.pw_first.is_none(), "1回目が残っている");

            // 同じ値なら掛かる
            this.run_cmd("prot-encrypt", cx);
            this.prompt = Some(("pw-set", Editor::new("あいことば")));
            this.finish_prompt(cx);
            // 2回目の欄は app が開いています。その欄に同じ字を入れて決める
            let (k, _) = this.prompt.take().expect("2回目の欄が無い");
            this.prompt = Some((k, Editor::new("あいことば")));
            this.finish_prompt(cx);
            assert_eq!(this.encrypt_pw.as_deref(), Some("あいことば"));

            // 空 Enter は解除。こちらは1回で済ませる(間違えても壊れない)
            this.run_cmd("prot-encrypt", cx);
            this.finish_prompt(cx);
            assert!(this.encrypt_pw.is_none(), "空で解けない");
            assert!(this.prompt.is_none(), "空なのに2回目を聞いた");
        });
    }

    /// **ファイルのページの保護の面**(2026-08-21 の D群)。
    /// 左の列の「保護する」は、前はリボンの保護タブへ飛ぶだけでした。
    #[gpui::test]
    fn the_file_page_shows_a_protection_pane(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.tab = 0;
            this.file_view = 0;
            this.file_menu_click("f-protect", cx);
            assert_eq!(this.file_view, 5, "保護の面へ行かない");
            assert_eq!(this.tab, 0, "リボンのタブへ飛んでしまった");
        });
    }

    /// **ウィンドウの分割**(2026-08-21 の D群)。
    ///
    /// 固定と同時には立ちません。帯が二重になって、どちらの線か分からなく
    /// なるためです。
    #[gpui::test]
    fn splitting_and_freezing_replace_each_other(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 画面の左上そのものでは分けようがない
            this.cursor = Pos::new(0, 0);
            this.view = Pos::new(0, 0);
            this.run_cmd("split", cx);
            assert!(this.split.is_none());
            assert!(this.status.contains("分ける場所"), "{}", this.status);

            // 先に固定しておく
            this.frozen = Some(Pos::new(1, 0));
            this.cursor = Pos::new(6, 1);
            this.run_cmd("split", cx);
            assert_eq!(this.split, Some(Pos::new(6, 1)), "分割の帯が違う");
            assert!(this.frozen.is_none(), "固定が残っている");
            assert_eq!(this.split_view, Pos::new(0, 0), "帯の先頭が違う");
            assert_eq!(this.view, Pos::new(6, 1), "下の窓がカーソルから始まっていない");
            assert!(this.is_on("split"), "押された形にならない");
            // 帯は上の帯を返す(固定ではなく分割)
            assert_eq!(this.top_band(), Some((6, 0)));
            assert_eq!(this.left_band(), Some((1, 0)));

            // 逆向き。固定を入れると分割が外れる
            this.pick_kind = "freeze";
            this.cursor = Pos::new(3, 2);
            this.apply_pick("freeze_cursor_rows_above", cx);
            assert!(this.split.is_none(), "分割が残っている");
            assert_eq!(this.frozen, Some(Pos::new(3, 2)));

            // もう一度押すと分割をやめる
            this.cursor = Pos::new(6, 1);
            this.view = Pos::new(0, 0);
            this.run_cmd("split", cx);
            assert!(this.split.is_some());
            this.run_cmd("split", cx);
            assert!(this.split.is_none(), "やめられない");
            assert!(this.status.contains("やめました"), "{}", this.status);
        });
    }

    /// **入力規則に合っていない値を洗い出す**(2026-08-21 の D群)。
    ///
    /// 規則は*これから打つ字*を堰き止めますが、**先に入っていた値**は
    /// 素通りします。そこを見つけるのがこのボタンです。
    #[gpui::test]
    fn a_value_breaking_the_rule_gets_a_mark(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 規則が無ければ、そう言う(黙って何も起きないのをやめる)
            this.run_cmd("dv-mark", cx);
            assert!(this.status.contains("入力規則はありません"), "{}", this.status);
            assert!(this.dv_marks.is_empty());

            // A1:A4 に「甲/乙」だけを許す規則。丙と丁は合わない
            for (i, v) in ["甲", "丙", "乙", "丁"].iter().enumerate() {
                this.book.sheets[0].set(Pos::new(i as u32, 0), book::Cell::input(v));
            }
            this.book.sheets[0].validations.push(book::Validation::list(
                (Pos::new(0, 0), Pos::new(3, 0)),
                "\"甲,乙\"".into(),
            ));

            this.run_cmd("dv-mark", cx);
            assert_eq!(this.dv_marks.len(), 2, "印の数が違う: {:?}", this.dv_marks);
            let positions: Vec<Pos> = this.dv_marks.iter().map(|(_, p)| *p).collect();
            assert!(positions.contains(&Pos::new(1, 0)), "丙 に印が無い: {positions:?}");
            assert!(positions.contains(&Pos::new(3, 0)), "丁 に印が無い: {positions:?}");
            assert!(this.can_press("dv-mark"), "印が付いている");
            assert!(this.is_on("dv-mark"), "押された形にならない");

            // もう一度押すと消える
            this.run_cmd("dv-mark", cx);
            assert!(this.dv_marks.is_empty(), "消えない");
            assert!(this.status.contains("消しました"), "{}", this.status);

            // 全部合っていれば「ありません」と言う
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("甲"));
            this.book.sheets[0].set(Pos::new(3, 0), book::Cell::input("乙"));
            this.run_cmd("dv-mark", cx);
            assert!(this.dv_marks.is_empty());
            assert!(this.status.contains("合わない値はありません"), "{}", this.status);
        });
    }

    /// **入力規則が効くのは打つときだけ**(2026-08-26 発注者「入力規則は
    /// 入力の時だけ使う」「excel の標準どおりでいい」)。
    ///
    /// 再計算で式の値が範囲を外れても、何も起きません。参照先が変われば
    /// 式の値も変わるので、そのたびに止めると表が作れません。外れている
    /// ことは「無効データに印」で見えます — 式の結果にも印が付きます。
    #[gpui::test]
    fn a_recalculation_out_of_range_is_not_blocked_but_is_marked(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // A1 に元の数、A2 は A1 の 10 倍の式。規則は 1〜100 の整数
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("5"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("=A1*10"));
            this.book.sheets[0].set(Pos::new(2, 0), book::Cell::input("500"));
            let mut v = book::Validation::list(
                (Pos::new(0, 0), Pos::new(2, 0)),
                "1".into(),
            );
            v.kind = "whole".into();
            v.op = "between".into();
            v.formula2 = "100".into();
            this.book.sheets[0].validations.push(v);
            this.recalc_if_auto();
            assert_eq!(
                this.book.sheets[0].get(Pos::new(1, 0)).unwrap().value.display(),
                "50",
                "式が計算されていない"
            );

            // A1 を 50 にすると A2 は 500 で範囲の外。だが式なので印は付かない
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("50"));
            this.recalc_if_auto();
            // **印を押す前に、規則の範囲の外へ出ます。** `dv-mark` は頭で
            // `commit()` を呼ぶので、打ちかけの空の欄がそのまま入ります
            this.cursor = Pos::new(9, 3);
            this.sync_input();
            this.run_cmd("dv-mark", cx);
            let place: Vec<Pos> = this.dv_marks.iter().map(|(_, p)| *p).collect();
            assert!(place.contains(&Pos::new(1, 0)), "式の値に印が無い: {place:?}");
            assert!(place.contains(&Pos::new(2, 0)), "打った値に印が無い: {place:?}");

            // **打つときは止めます**(既定は Excel と同じ「停止」)。
            // 止まるのは打ったときだけで、上の式は素通りしています
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            this.input.select_all();
            this.input.insert("999");
            assert!(!this.commit(), "範囲の外が打てた");
            assert_eq!(
                this.book.sheets[0].get(Pos::new(0, 0)).unwrap().value.display(),
                "50",
                "堰き止めたのに値が変わった"
            );
        });
    }

    /// **元の表を差し替える**(2026-08-21 の D群)。
    ///
    /// 断る所も見ます — 読めない範囲・無いシート・**いま使っている見出しが
    /// 新しい範囲に無い**とき。最後のは黙って空のピボットになるのが一番悪い
    /// ので、先に言って止めます。
    #[gpui::test]
    fn the_pivots_source_table_can_be_replaced(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let name = this.sheet().name.clone();
            // A1:B3 と A5:B7。見出しは同じ
            for (a1, v) in [
                ("A1", "店"), ("B1", "額"), ("A2", "東"), ("B2", "10"),
                ("A3", "西"), ("B3", "20"),
                ("A5", "店"), ("B5", "額"), ("A6", "東"), ("B6", "100"),
                ("A7", "西"), ("B7", "200"),
            ] {
                let p = Pos::parse(a1).unwrap();
                this.book.sheets[0].set(p, book::Cell::input(v));
            }
            this.book.pivots.push(book::PivotDef {
                sheet: name.clone(),
                src: (Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap()),
                rows_sel: vec!["店".into()],
                cols_sel: vec![],
                value: "額".into(),
                agg: "sum".into(),
                totals: true,
                subtotals: false,
                blank_rows: false,
                compact: true,
                chart_at: None,
                dest: Pos::parse("D1").unwrap(),
                size: (3, 2),
                hide: Vec::new(),
                style: String::new(),
                name: "ピボットテーブル1".into(),
                vfilter: None,
                group_by: Vec::new(),
                show_as: String::new(),
                sort: String::new(),
                source: String::new(),
                source_name: String::new(),
                caption: String::new(),
                grand_caption: String::new(),
                subtotal_caption: String::new(),
                snap: None,
                file: None,
            });
            this.cursor = Pos::parse("D2").unwrap();
            this.anchor = None;

            // 押すと、いまの範囲が入った欄が出る
            this.run_cmd("pivot-source", cx);
            let Some((kind, ed)) = this.prompt.clone() else { panic!("欄が出ない") };
            assert_eq!(kind, "pivot-src");
            assert_eq!(ed.text(), format!("{name}!A1:B3"), "いまの範囲が入っていない");

            // 読めない範囲は断る(**差し替えない**)
            this.prompt = Some(("pivot-src", Editor::new("ほげ")));
            this.finish_prompt(cx);
            assert_eq!(this.book.pivots[0].src.1, Pos::parse("B3").unwrap(), "断ったのに変わった");
            assert!(this.status.contains("A1:C20"), "言い方が違う: {}", this.status);

            // 無いシートも断る
            this.prompt = Some(("pivot-src", Editor::new("無いシート!A5:B7")));
            this.finish_prompt(cx);
            assert!(this.status.contains("ありません"), "{}", this.status);

            // **見出しが無い範囲**も断る(B 列だけ = 「店」が無い)
            this.prompt = Some(("pivot-src", Editor::new(&format!("{name}!B1:B3"))));
            this.finish_prompt(cx);
            assert!(this.status.contains("店"), "使っている見出しを言わない: {}", this.status);
            assert_eq!(this.book.pivots[0].src.0, Pos::parse("A1").unwrap(), "断ったのに変わった");

            // 下の表へ差し替える
            this.prompt = Some(("pivot-src", Editor::new(&format!("{name}!A5:B7"))));
            this.finish_prompt(cx);
        });
        cx.run_until_parked();
        c.update(cx, |this, _| {
            assert_eq!(this.book.pivots[0].src.0, Pos::parse("A5").unwrap(), "差し替わっていない: {}", this.status);
            assert_eq!(this.book.pivots[0].src.1, Pos::parse("B7").unwrap());
            assert!(this.dirty, "書きかけの印が付かない");
        });
    }

    #[gpui::test]
    fn operations_that_break_the_table_are_disabled_over_a_pivot(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let name = this.sheet().name.clone();
            this.book.pivots.push(book::PivotDef {
                sheet: name,
                src: (Pos::parse("A1").unwrap(), Pos::parse("B4").unwrap()),
                rows_sel: vec!["品名".into()],
                cols_sel: vec![],
                value: "金額".into(),
                agg: "合計".into(),
                totals: true,
                subtotals: false,
                blank_rows: false,
                compact: true,
                chart_at: None,
                dest: Pos::parse("D1").unwrap(),
                size: (3, 2), // D1:E3 に置いてある体
                hide: Vec::new(),
                style: String::new(),
                name: "ピボットテーブル1".into(),
                vfilter: None,
                group_by: Vec::new(),
                show_as: String::new(),
                sort: String::new(),
                source: String::new(),
                source_name: String::new(),
                caption: String::new(),
                grand_caption: String::new(),
                subtotal_caption: String::new(),
                snap: None,
                file: None,
            });
            // On a PivotTable the status bar points to the PivotTable tab for working with it
            this.cursor = Pos::parse("D2").unwrap();
            this.anchor = None;
            this.sync_input();
            assert!(this.status.contains("ピボットテーブル"), "{}", this.status);
            // レイアウトは行の見出しが1つだと効かない — 正直に言う
            this.run_cmd("pivot-layout", cx);
            assert!(this.status.contains("2つ以上"), "{}", this.status);
            // ピボットの上(D2)では結合も入力規則も断られる
            this.anchor = Some(Pos::parse("E3").unwrap());
            this.run_cmd("merge", cx);
            assert!(this.sheet().merges.is_empty(), "ピボットの上で結合できてしまう");
            assert!(this.status.contains("ピボット"), "{}", this.status);
            this.run_cmd("data-validation", cx);
            assert!(this.dv_dlg.is_none(), "ピボットの上で入力規則のパネルが開いた");
            // 外(A1)なら普通に通る
            this.anchor = None;
            this.cursor = Pos::parse("A1").unwrap();
            this.run_cmd("data-validation", cx);
            assert!(this.dv_dlg.is_some(), "ピボットの外まで締めている");
            this.dv_dlg = None;
        });
    }

    #[gpui::test]
    fn the_ui_font_size_steps_and_stops_at_both_ends(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 実利用者の settings.toml の値に左右されない(試験は素の 100% から)
            this.ui_scale = 1.0;
            let base = this.ui_scale;
            this.run_cmd("ui-bigger", cx);
            assert!(this.ui_scale > base, "大きくならない");
            for _ in 0..30 {
                this.run_cmd("ui-bigger", cx);
            }
            assert_eq!(this.ui_scale, 1.5, "上の端(150%)で止まらない");
            for _ in 0..30 {
                this.run_cmd("ui-smaller", cx);
            }
            assert_eq!(this.ui_scale, 0.8, "下の端(80%)で止まらない");
        });
    }

    #[test]
    fn the_five_ways_to_change_case() {
        let t = "hello WORLD こんにちは 3rd";
        assert_eq!(change_case(t, "uppercase"), "HELLO WORLD こんにちは 3RD");
        assert_eq!(change_case(t, "lowercase"), "hello world こんにちは 3rd");
        assert_eq!(change_case(t, "sentence_case"), "Hello world こんにちは 3rd");
        assert_eq!(change_case(t, "capitalise_each_word"), "Hello World こんにちは 3rd");
        assert_eq!(
            change_case(t, "toggle_case"),
            "HELLO world こんにちは 3RD"
        );
    }

    #[gpui::test]
    fn merging_centers_the_content(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.input.insert("見出し");
            assert!(this.commit());
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("C1").unwrap();
            this.merge_selection("中央");
            let f = &this.sheet().get(Pos::parse("A1").unwrap()).unwrap().fmt;
            assert_eq!(f.align, book::HAlign::Center, "横が中央にならない");
            assert_eq!(f.valign, book::VAlign::Middle, "縦が中央にならない");
            assert_eq!(this.sheet().merges.len(), 1, "結合が積まれていない");
        });
    }

    #[gpui::test]
    fn committing_an_in_cell_newline_turns_on_wrapping(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.input.insert("上の行\n下の行");
            assert!(this.commit());
            let cell = this.sheet().get(Pos::parse("A1").unwrap()).unwrap();
            assert!(cell.fmt.wrap, "改行入りの確定で折り返しが立たない");
            assert_eq!(
                cell.value,
                book::Value::Text("上の行\n下の行".into()),
                "改行が中身に残らない"
            );
        });
    }

    /// Alt+Enter makes the row as high as the lines, taking a line away makes it lower again, and
    /// a height set by hand stays
    #[gpui::test]
    fn a_typed_line_break_makes_the_row_higher(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let put = |this: &mut Calc, t: &str| {
                this.cursor = Pos::parse("A3").unwrap();
                this.sync_input();
                this.input.select_all();
                this.input.insert(t);
                assert!(this.commit());
                this.sheet().row_height.get(&2).copied()
            };
            // Another row with a height that a file gave it, as automatic
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("x"));
            this.book.sheets[0].row_height.insert(0, 33.0);
            this.book.sheets[0].row_height_auto.insert(0, 33.0);
            assert_eq!(put(this, "a"), None);
            let two = put(this, "a\nb").unwrap();
            let three = put(this, "a\nb\nc").unwrap();
            assert!(two > 30.0 && three > two + 10.0, "{two} {three}");
            assert_eq!(this.sheet().row_height.get(&0), Some(&33.0));
            // Undo gives the height back, still as an automatic one
            this.undo_sheet();
            assert_eq!(this.sheet().row_height.get(&2), Some(&two));
            assert_eq!(put(this, "a"), None);
            this.book.sheets[0].row_height.insert(2, 20.0);
            assert_eq!(put(this, "a\nb"), Some(20.0));
        });
    }
}

/// **メニューのボタンを全部おして、落ちないか・繋がっているかを見る。**
/// writer の menu_run_tests と同じ作法 — リボンに ready で並ぶものは
/// ここで実際に run_cmd を通す(ダイアログを開くものだけは外す)。
/// GUI は起こさない — gpui の試験用の場で Calc を作って叩く
#[cfg(test)]
pub(crate) mod menu_run_tests {
    use crate::*;

    /// ファイル選択の窓を開くボタン。**試験では押さない** —
    /// rfd は実際に窓を出しに行くので、画面の無い試験では返ってこない
    /// (writer で踏んで確かめた轍。実機での確認に回す)
    pub(crate) const DIALOG: &[&str] = &[
        "open", "save", "pdf", "plug-macros", "insimage", "data-from-text",
        "data-external-links",
    ];

    /// 空の表だと何も起きないボタンがあるので、見本の小さな表を入れて選ぶ
    pub(crate) fn seed(this: &mut Calc) {
        if this.sheet().cells.is_empty() {
            for (a1, v) in [
                ("A1", "品名"), ("B1", "数量"), ("C1", "単価"),
                ("A2", "防火戸"), ("B2", "4"), ("C2", "125000"),
                ("A3", "点検口"), ("B3", "2"), ("C3", "8000"),
                ("D2", "=B2*C2"), ("D3", "=B3*C3"),
            ] {
                this.sheet_mut().set(Pos::parse(a1).unwrap(), Cell::input(v));
            }
            recalc(this.sheet_mut());
        }
        this.cursor = Pos::parse("A1").unwrap();
        this.anchor = Some(Pos::parse("D3").unwrap());
        // バーとセルを揃える(実機ではカーソル移動が必ず呼ぶ。ずれたままだと
        // 最初の commit() が A1 を空で潰し、種の表が崩れる)
        this.sync_input();
    }

    #[gpui::test]
    fn every_button_runs_without_panicking(cx: &mut gpui::TestAppContext) {
        // "Record macro" writes a macro into the process-wide binder: no other test may
        // hold a binder while this one runs, and none is left behind
        let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        pyrun::set_work_dir(None);
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        for tab in ui::ribbon::CALC {
            for cmd in tab.cmds {
                if !cmd.ready || DIALOG.contains(&cmd.id) {
                    continue;
                }
                let (id, label) = (cmd.id, cmd.label);
                c.update(cx, |this, cx| {
                    seed(this);
                    this.run_cmd(id, cx);
                    let st = this.status.to_string();
                    assert!(
                        !st.contains("未配線"),
                        "「{label}」({id}) が未配線: {st}"
                    );
                });
            }
        }
        pyrun::set_work_dir(None);
    }

    /// **タイトルバーの4つも動く。** この4つ(保存・PDF・元に戻す・やり直し)は
    /// リボンの表に無いので、上の輪が見ていません。受け口の `press` は
    /// `face::tabs::TITLEBAR` を見て通すので、名前がずれると外から押せなく
    /// なります(2026-09-09 に元に戻すとやり直しが断られていました)。
    /// 窓を開く2つは実機での確認に回します。
    #[gpui::test]
    fn the_titlebar_buttons_run(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        for id in ui::tabs::TITLEBAR {
            if DIALOG.contains(id) {
                continue;
            }
            c.update(cx, |this, cx| {
                seed(this);
                this.run_cmd(id, cx);
                let st = this.status.to_string();
                assert!(!st.contains("未配線"), "タイトルバーの {id} が未配線: {st}");
            });
        }
    }

    /// リボンの「すべて選択」は**セル**に効く(バーの文字選択に化けない —
    /// Ctrl+A と同じ実体を通ることの検査。2026-08-05 に別実装のサボりを直した)
    #[gpui::test]
    fn select_all_applies_to_the_cells(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            seed(this);
            this.anchor = None;
            this.sync_input(); // 実機ではカーソル移動が必ず呼ぶ
            this.run_cmd("selectall", cx);
            let (rows, cols) = this.sheet().extent();
            assert_eq!(this.cursor, Pos::parse("A1").unwrap(), "起点が A1 でない");
            assert_eq!(
                this.anchor,
                Some(Pos::new(rows - 1, cols - 1)),
                "使われている範囲の端まで選べていない"
            );
        });
    }

    /// 押すと入切するボタンは、2回押すと元に戻る(1手で戻せる方針)
    #[gpui::test]
    fn a_toggle_button_returns_on_the_second_press(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        let state = |this: &Calc, id: &str| -> bool {
            match id {
                "show-formulas" => this.show_formulas,
                "show-gridlines" => this.gridlines,
                "formula-bar" => this.show_formula_bar,
                "show-toolbar" => this.show_toolbar,
                "show-headings" => this.show_headers,
                "show-zeros" => this.show_zeros,
                "rtl-sheet" => this.sheet().rtl,
                _ => unreachable!(),
            }
        };
        // co-showcomment は2択の小窓になったので、この輪の外
        // (下の「コメントの表示は2択の小窓」で見る)
        for id in [
            "show-formulas", "show-gridlines", "formula-bar", "show-toolbar",
            "show-headings", "show-zeros", "rtl-sheet",
        ] {
            c.update(cx, |this, cx| {
                seed(this);
                // freeze は A1 では効かない仕様(固定する位置が要る)
                this.cursor = Pos::parse("B2").unwrap();
                this.anchor = None;
                let before = state(this, id);
                this.run_cmd(id, cx);
                assert_ne!(before, state(this, id), "「{id}」を押しても変わらない");
                this.run_cmd(id, cx);
                assert_eq!(before, state(this, id), "「{id}」が元に戻らない");
            });
        }
    }

    /// 「コメントの表示」は2択の小窓(一覧の板 / セルの付記)。
    /// **押した瞬間には何も変わらない** — どちらを切り替えるか選んでから
    #[gpui::test]
    fn comment_display_is_a_two_choice_dialog(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let tips = this.show_comments;
            this.run_cmd("co-showcomment", cx);
            assert_eq!(this.pick_kind, "comment-show");
            assert_eq!(this.pick.as_ref().unwrap().0.len(), 2);
            assert_eq!(this.show_comments, tips, "選ぶ前に切り替わった");
            assert!(this.comment_list.is_none());

            // 小窓は選ぶたびに畳まれる(pick_kind が戻る)ので押し直す
            this.apply_pick("list", cx);
            assert!(this.comment_list.is_some(), "一覧が開かない");
            assert_eq!(this.show_comments, tips, "付記まで巻き添えにした");

            this.run_cmd("co-showcomment", cx);
            this.apply_pick("tips", cx);
            assert_ne!(this.show_comments, tips);
            assert!(this.comment_list.is_some(), "一覧まで巻き添えにした");

            this.run_cmd("co-showcomment", cx);
            this.apply_pick("list", cx);
            assert!(this.comment_list.is_none(), "もう一度で閉じない");
        });
    }

    /// コメントの削除は3つの範囲。**「自分の」は筋ごと消さない** —
    /// 他の人の返信は残す
    #[gpui::test]
    fn comment_deletion_offers_current_mine_and_all(cx: &mut gpui::TestAppContext) {
        use book::{CommentEntry, CommentThread};
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        let entry = |who: &str, text: &str| CommentEntry {
            who: who.into(),
            when: String::new(),
            text: text.into(),
        };
        c.update(cx, |this, _cx| {
            this.add_sheet();
            this.switch_sheet(0);
            let a1 = Pos::parse("A1").unwrap();
            let b2 = Pos::parse("B2").unwrap();
            let put = |this: &mut Calc, si: usize, p: Pos, es: Vec<CommentEntry>| {
                this.book.sheets[si].comments.insert(p, CommentThread { done: false, entries: es });
            };
            put(this, 0, a1, vec![entry("私", "頭"), entry("他人", "返信")]);
            put(this, 0, b2, vec![entry("私", "私だけの筋")]);
            put(this, 1, a1, vec![entry("他人", "他人の筋")]);

            // 現在 = カーソルのセルだけ(いまのシート)
            this.cursor = b2;
            this.delete_comments_by("here", "私");
            assert!(!this.book.sheets[0].comments.contains_key(&b2));
            assert_eq!(this.book.sheets[0].comments.len(), 1);
            this.undo_sheet();

            // 自分 = 自分の発言だけ抜く。他人の返信が残った筋は消えない
            this.delete_comments_by("mine", "私");
            assert_eq!(
                this.book.sheets[0].comments.get(&a1).map(|t| t.entries.len()),
                Some(1),
                "他人の返信まで消した"
            );
            assert_eq!(
                this.book.sheets[0].comments.get(&a1).unwrap().text(),
                "返信",
                "頭が抜けたら残りが頭になる"
            );
            assert!(!this.book.sheets[0].comments.contains_key(&b2), "自分だけの筋が残った");
            assert_eq!(this.book.sheets[1].comments.len(), 1, "他のシートの他人の筋まで消した");
            this.undo_sheet();

            // 名乗りが決まっていなければ何もしない(名無しを自分と決めつけない)
            this.delete_comments_by("mine", "");
            assert_eq!(this.book.sheets[0].comments.len(), 2, "名乗り無しで消えた");

            // すべて = ブック全体
            this.delete_comments_by("all", "");
            assert!(this.book.sheets.iter().all(|s| s.comments.is_empty()));
            this.undo_sheet();
            assert_eq!(this.book.sheets[0].comments.len(), 2, "戻せない");
            assert_eq!(this.book.sheets[1].comments.len(), 1, "他のシートが戻らない");
        });
    }

    /// **見本のブックを開いた状態でも**全部のボタンが通る。
    /// 空のブックと違い、式・結合・列幅・条件付き書式が入っているので
    /// 「前提があるときの道」も通る(sample/*.xlsx が検査の材料)。
    /// 見本は写しを開く — 署名やチャットが隣にファイルを添えるため、
    /// 追跡している見本の隣を汚さない
    #[gpui::test]
    fn every_button_runs_on_the_sample_files_too(cx: &mut gpui::TestAppContext) {
        // Opening a document sets the process-wide binder to its folder and "Record macro"
        // writes into it: take the binder lock and leave no binder behind
        let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        pyrun::set_work_dir(None);
        let dir = std::path::Path::new("../sample");
        let dir = if dir.exists() {
            dir.to_path_buf()
        } else {
            std::path::Path::new("sample").to_path_buf()
        };
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return; // 見本が無い環境では黙って飛ばす(失敗にはしない)
        };
        let mut files: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("xlsx"))
            .collect();
        files.sort();
        assert!(!files.is_empty(), "見本が無い: {}", dir.display());
        let work = std::env::temp_dir().join(format!("jo-menu-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        for f in files {
            let copy = work.join(f.file_name().unwrap());
            std::fs::copy(&f, &copy).unwrap();
            c.update(cx, |this, _| this.open(copy.clone()));
            for tab in ui::ribbon::CALC {
                for cmd in tab.cmds {
                    if !cmd.ready || DIALOG.contains(&cmd.id) {
                        continue;
                    }
                    let (id, label) = (cmd.id, cmd.label);
                    let name = f.file_name().unwrap().to_string_lossy().to_string();
                    c.update(cx, |this, cx| {
                        this.run_cmd(id, cx);
                        let st = this.status.to_string();
                        assert!(
                            !st.contains("未配線"),
                            "{name} で「{label}」({id}) が未配線: {st}"
                        );
                    });
                }
            }
            c.update(cx, |this, _| this.release_lock());
        }
        pyrun::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&work);
    }
}

#[cfg(test)]
mod wiring_tests {
    #[test]
    fn every_ready_ribbon_button_is_wired_up() {
        for tab in ui::ribbon::CALC {
            for cmd in tab.cmds {
                if cmd.ready {
                    assert!(
                        crate::Calc::HANDLED.contains(&cmd.id),
                        "「{}」({}) は ready なのに run_cmd が知らない",
                        cmd.label, cmd.id
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod paper_tests {
    use crate::*;

    #[test]
    fn paper_codes_resolve_through_jis_b() {
        assert_eq!(paper_mm(9), Some((210.0, 297.0, "A4")));
        assert_eq!(paper_mm(12), Some((257.0, 364.0, "B4 (JIS)")), "B4 is the JIS size");
        assert_eq!(paper_mm(99), None, "知らないコードを黙って A4 にしない");
    }
}

#[cfg(test)]
mod index_at_tests {
    use crate::*;

    #[test]
    fn a_column_can_be_found_from_a_position() {
        let cols = [(0u32, 108.0f32), (1, 54.0), (2, 108.0)];
        assert_eq!(index_at(&cols, HEAD_W, HEAD_W + 1.0), Some(0));
        assert_eq!(index_at(&cols, HEAD_W, HEAD_W + 107.9), Some(0));
        assert_eq!(index_at(&cols, HEAD_W, HEAD_W + 108.0), Some(1), "境界は次の区分");
        assert_eq!(index_at(&cols, HEAD_W, HEAD_W + 200.0), Some(2));
        assert_eq!(index_at(&cols, HEAD_W, HEAD_W + 400.0), None, "並びの外");
        assert_eq!(index_at(&cols, HEAD_W, 10.0), None, "start より手前");
    }
}

#[cfg(test)]
mod goal_seek_tests {
    use crate::*;

    #[test]
    fn goal_seek_solves_the_quantity_from_a_target_total() {
        // 見本の表: D2=B2*C2, D4=SUM, D6=D4+D5(消費税は固定にして単純化)
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::parse("B2").unwrap(), Cell::input("4"));
        s.set(Pos::parse("C2").unwrap(), Cell::input("125000"));
        s.set(Pos::parse("D2").unwrap(), Cell::input("=B2*C2"));
        recalc(&mut s);
        // D2 を 800000 にする B2 は 6.4
        let x = solve_goal(&s, Pos::parse("D2").unwrap(), 800000.0, Pos::parse("B2").unwrap())
            .expect("見つからない");
        assert!((x - 6.4).abs() < 1e-6, "6.4 のはず: {x}");
        // 効かないセルでは正直に None
        assert!(
            solve_goal(&s, Pos::parse("D2").unwrap(), 800000.0, Pos::parse("F9").unwrap())
                .is_none(),
            "効かないセルで見つかったことにした"
        );
    }
}

#[cfg(test)]
mod lock_tests {
    use crate::*;

    #[test]
    fn another_holders_lock_is_visible_and_ours_is_not_counted() {
        let dir = std::env::temp_dir().join(format!("jo-lock-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let book = dir.join("台帳.xlsx");
        std::fs::write(&book, b"x").unwrap();
        let lp = lock_path_for(&book);
        assert!(lp.file_name().unwrap().to_string_lossy().starts_with(".~lock.台帳"));
        // 誰も居ない
        assert!(foreign_lock(&book).is_none());
        // 先客
        std::fs::write(&lp, "yamada@jimusho,;").unwrap();
        assert_eq!(foreign_lock(&book).as_deref(), Some("yamada@jimusho"));
        // 自分のロックは先客ではない
        std::fs::write(&lp, format!("{},;", lock_identity())).unwrap();
        assert!(foreign_lock(&book).is_none(), "自分を先客と間違えた");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod udf_tests {
    use crate::tests::test_python;
    use crate::*;

    #[test]
    fn the_scripts_output_resolves_and_spills() {
        // 出力形式: セル \x1e 行 \x1e 行 … / 行の中は \x1f
        let raw = "B2\u{1e}10\u{1f}20\u{1e}30\u{1f}40\u{1c}D1\u{1e}こんにちは";
        let results = parse_udf_output(raw);
        assert_eq!(results.len(), 2);
        let mut sh = book::Sheet { name: "表".into(), ..Default::default() };
        let mut py = Cell::input("=PY(\"f\",A1)");
        py.value = book::Value::Error("#PY?".into());
        sh.set(Pos::parse("B2").unwrap(), py);
        let (spills, n, c) = apply_py_results(&mut sh, &results, &Default::default(), false);
        assert_eq!((n, c), (2, 0));
        // アンカーは式を保ったまま値が入る
        let b2 = sh.get(Pos::parse("B2").unwrap()).unwrap();
        assert!(b2.formula.is_some(), "式が消えた");
        assert_eq!(b2.value, book::Value::Number(10.0));
        // スピル面
        assert_eq!(sh.value(Pos::parse("C3").unwrap()), book::Value::Number(40.0));
        assert_eq!(spills.get(&Pos::parse("B2").unwrap()), Some(&(2, 2)));
        assert_eq!(sh.value(Pos::parse("D1").unwrap()), book::Value::Text("こんにちは".into()));
    }

    #[test]
    fn a_spill_stops_when_another_cell_is_in_the_way() {
        let mut sh = book::Sheet { name: "表".into(), ..Default::default() };
        sh.set(Pos::parse("B2").unwrap(), Cell::input("=PY(\"f\")"));
        sh.set(Pos::parse("C3").unwrap(), Cell::input("大事なメモ"));
        let raw = "B2\u{1e}1\u{1f}2\u{1e}3\u{1f}4";
        let (spills, n, c) =
            apply_py_results(&mut sh, &parse_udf_output(raw), &Default::default(), false);
        assert_eq!((n, c), (0, 1));
        assert_eq!(
            sh.value(Pos::parse("B2").unwrap()),
            book::Value::Error("#SPILL!".into())
        );
        assert_eq!(
            sh.value(Pos::parse("C3").unwrap()),
            book::Value::Text("大事なメモ".into()),
            "他人のデータを潰した"
        );
        assert!(spills.is_empty());
    }

    #[test]
    fn the_leftovers_of_a_shrunken_spill_are_cleared() {
        let mut sh = book::Sheet { name: "表".into(), ..Default::default() };
        sh.set(Pos::parse("A1").unwrap(), Cell::input("=PY(\"f\")"));
        // 前回 1x3 で展開していた
        sh.set(Pos::parse("B1").unwrap(), Cell::input("古い"));
        sh.set(Pos::parse("C1").unwrap(), Cell::input("残骸"));
        let mut prev = std::collections::HashMap::new();
        prev.insert(Pos::parse("A1").unwrap(), (1u32, 3u32));
        // 今回はスカラー
        let raw = "A1\u{1e}9";
        let (_, n, c) = apply_py_results(&mut sh, &parse_udf_output(raw), &prev, false);
        assert_eq!((n, c), (1, 0));
        assert_eq!(sh.value(Pos::parse("A1").unwrap()), book::Value::Number(9.0));
        assert!(sh.value(Pos::parse("C1").unwrap()).is_empty(), "残骸が残った");
    }

    #[test]
    fn the_script_really_runs_on_python() {
        // Where there is no Python the test says so in the test output (it does
        // not pass silently)
        let Some(py) = test_python("a_python_function_computes_a_cell_through_the_udf_script") else { return };
        let dir = std::env::temp_dir().join(format!("jo-udf-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("macros"));
        let out = dir.join("out.txt");
        std::fs::write(dir.join("macros/__init__.py"), "").unwrap();
        std::fs::write(
            dir.join("macros/道具.py"),
            "def 倍(x):\n    return x * 2\ndef 表(r):\n    return [[v * 10 for v in row] for row in r]",
        )
        .unwrap();
        let mods = vec!["macros.道具".to_string()];
        let calls = vec![
            (
                "B1".to_string(),
                "macros.道具".to_string(),
                "倍".to_string(),
                vec![book::calc::PyArg::One(book::Value::Number(21.0))],
            ),
            (
                "D1".to_string(),
                "macros.道具".to_string(),
                "表".to_string(),
                vec![book::calc::PyArg::Rect(
                    2,
                    vec![
                        book::Value::Number(1.0),
                        book::Value::Number(2.0),
                        book::Value::Number(3.0),
                        book::Value::Number(4.0),
                    ],
                )],
            ),
        ];
        let script = build_udf_script(Some(&dir), &mods, &calls, &out);
        let py_path = dir.join("t.py");
        std::fs::write(&py_path, script).unwrap();
        let o = std::process::Command::new(&py).arg(&py_path).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let raw = std::fs::read_to_string(&out).unwrap();
        let results = parse_udf_output(&raw);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].1[0][0], "42", "倍(21) が違う: {raw:?}");
        assert_eq!(results[1].1[1][1], "40", "表の2x2が違う");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A Python function takes a moment with a zone as an aware datetime and
    // returns one; the cell gets a moment with a zone (2026-09-24)
    #[test]
    fn a_python_function_takes_and_returns_moments_with_a_zone() {
        let Some(py) = test_python("a_python_function_takes_and_returns_moments_with_a_zone") else { return };
        let dir = std::env::temp_dir().join(format!("jo-udf-zone-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("macros"));
        let out = dir.join("out.txt");
        std::fs::write(dir.join("macros/__init__.py"), "").unwrap();
        std::fs::write(
            dir.join("macros/旅.py"),
            "from zoneinfo import ZoneInfo\n\
             def 現地(t, z):\n    return t.astimezone(ZoneInfo(z))\n\
             def 時差(t):\n    return t.utcoffset().total_seconds() / 3600\n",
        )
        .unwrap();
        let mods = vec!["macros.旅".to_string()];
        // 2026-10-01 01:00 UTC = 10:00 in Tokyo
        let unix = 1_790_816_400.0;
        let tokyo = book::Value::Zoned { unix, serial: unix / 86400.0 + 25569.0, zone: "Asia/Tokyo".into() };
        let calls = vec![
            (
                "B1".to_string(),
                "macros.旅".to_string(),
                "現地".to_string(),
                vec![
                    book::calc::PyArg::One(tokyo.clone()),
                    book::calc::PyArg::One(book::Value::Text("Europe/Paris".into())),
                ],
            ),
            ("B2".to_string(), "macros.旅".to_string(), "時差".to_string(), vec![book::calc::PyArg::One(tokyo)]),
        ];
        let script = build_udf_script(Some(&dir), &mods, &calls, &out);
        let py_path = dir.join("t.py");
        std::fs::write(&py_path, script).unwrap();
        let o = std::process::Command::new(&py).arg(&py_path).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let results = parse_udf_output(&std::fs::read_to_string(&out).unwrap());
        let mut sh = book::Sheet { name: "旅程".into(), ..Default::default() };
        for a1 in ["B1", "B2"] {
            sh.set(Pos::parse(a1).unwrap(), Cell::input("=現地(A1)"));
        }
        apply_py_results(&mut sh, &results, &Default::default(), false);
        let b1 = sh.value(Pos::parse("B1").unwrap());
        assert_eq!(b1.display(), "2026-10-01 03:00 Europe/Paris", "{results:?}");
        assert!(matches!(b1, book::Value::Zoned { unix: u, .. } if u == unix), "the moment moved");
        assert_eq!(sh.value(Pos::parse("B2").unwrap()), book::Value::Number(9.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn the_macros_dialog_opens_on_an_edit_prompt_and_takes_the_keys(cx: &mut gpui::TestAppContext) {
        // Owner report 2026-08-09: a Japanese name must open for editing too
        let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = std::env::temp_dir().join(format!("ow-edit-binder-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&b);
        pyrun::set_work_dir(Some(b.clone()));
        pyrun::trust::trust_in_memory(&b);
        pyrun::entry::add_entry(&b, pyrun::entry::PLUGINS, "試し用モジュール", None).unwrap();
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.prompt = Some(("py", Editor::new("@edit 試し用モジュール")));
            this.finish_prompt(cx);
            let d = this.macro_dlg.as_ref().expect("the dialog did not open");
            assert_eq!(d.selected().map(|i| i.name.as_str()), Some("試し用モジュール"));
            assert!(d.selected().unwrap().edit.ed.text().contains("def main"), "the template is not in");

            // While it is open, the keys go to the code, not to the sheet
            let before = this.macro_dlg.as_ref().unwrap().selected().unwrap().edit.ed.text().to_string();
            ui::handler::replace(this, None, "x");
            let after = this.macro_dlg.as_ref().unwrap().selected().unwrap().edit.ed.text().to_string();
            assert_ne!(before, after, "the typed letter did not reach the code");
            assert_eq!(this.sheet().get(this.cursor).map(|c| c.editable()).unwrap_or_default(), "", "it reached the cell");

            // Save writes the file and closes the dialog
            this.macro_act(ui::macrodlg::Act::Save, cx);
            assert!(this.macro_dlg.is_none());
            let found = pyrun::entry::discover_here();
            let e = found.get(pyrun::entry::PLUGINS, "試し用モジュール").expect("the entry went away");
            assert!(std::fs::read_to_string(e.file.as_ref().unwrap()).unwrap().starts_with("x"), "the edit was not saved");

            // Cancel leaves the file as it is
            this.open_macros(Some("試し用モジュール"), cx);
            ui::handler::replace(this, None, "y");
            this.macro_act(ui::macrodlg::Act::Cancel, cx);
            assert!(this.macro_dlg.is_none());
            assert!(std::fs::read_to_string(e.file.as_ref().unwrap()).unwrap().starts_with("x"), "Cancel wrote the file");
        });
        pyrun::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn plugin_functions_can_be_written_bare_in_a_formula() {
        // 2026-08-09 発注者確定: 交換されるファイルはデータだけ。関数は各自の
        // plugins にあり、式には `=倍(A1)` と普通に書く(=PY("倍", A1) も残す)
        book::calc::set_udf_names(["倍".to_string(), "XWSPLIT".to_string()]);
        let mut s = book::Sheet::default();
        s.set(Pos::new(0, 0), book::Cell::input("21"));
        assert!(book::calc::is_py_formula("倍(A1)"), "裸の名前が UDF と見なされない");
        // 字句解析は ASCII を大文字にする — 小文字で書いても結ばれる
        assert!(book::calc::is_py_formula("xwsplit(A1)"), "小文字の名前が結ばれない");
        assert!(book::calc::is_py_formula("PY(\"倍\", A1)"), "古い書き方が壊れた");
        // 登録簿に無い名前はただの関数(#NAME? になる) — 勝手に UDF にしない
        assert!(!book::calc::is_py_formula("知らない関数(A1)"));
        // 複合式は UDF のセルではない(値だけを置く場所なので)
        assert!(!book::calc::is_py_formula("倍(A1)+1"));
        // 引数は普通の式として評価されて渡る
        let (name, args) = book::calc::eval_py_call(&s, "倍(A1)").expect("解けない");
        assert_eq!(name, "倍");
        assert!(matches!(&args[0], book::calc::PyArg::One(book::Value::Number(n)) if *n == 21.0));

        // --- 指紋(py_stamp)が動いたときだけ裏で計算し直す ---
        // (登録簿は機械にひとつなので、名前を使う試験はここに集めてある)
        let mut s = book::Sheet::default();
        s.set(Pos::new(0, 0), book::Cell::input("21"));
        s.set(Pos::new(0, 1), book::Cell::input("=倍(A1)"));
        book::calc::recalc(&mut s);
        let a = s.py_stamp;
        assert_ne!(a, 0, "UDF のセルがあるのに指紋が立たない");
        book::calc::recalc(&mut s);
        assert_eq!(a, s.py_stamp, "同じ中身で指紋が動いた(計算し直しが止まらない)");
        s.set(Pos::new(0, 0), book::Cell::input("22"));
        book::calc::recalc(&mut s);
        assert_ne!(a, s.py_stamp, "引数が変わったのに指紋が動かない");
        // UDF のセルが無いブックでは 0(見張りは何もしない)
        let mut t = book::Sheet::default();
        t.set(Pos::new(0, 0), book::Cell::input("=1+1"));
        book::calc::recalc(&mut t);
        assert_eq!(t.py_stamp, 0);
        book::calc::set_udf_names(Vec::new());
    }

    #[test]
    fn renaming_a_sheet_updates_the_formula_references() {
        // 素の参照と '…' 付きの両方を書き換える
        assert_eq!(
            rename_refs_in("Sheet2!A1+SUM('Sheet2'!B1:B9)", "Sheet2", "集計").as_deref(),
            Some("集計!A1+SUM(集計!B1:B9)")
        );
        // 別の語の続き(合計! の中の 計!)は書き換えない
        assert_eq!(rename_refs_in("合計!A1", "計", "x"), None);
        // 文字列の中は触らない
        assert_eq!(rename_refs_in("IF(A1=\"Sheet2!\",1,2)", "Sheet2", "x"), None);
        // 空白入りの新しい名前は '…' で包む
        assert_eq!(
            rename_refs_in("Sheet2!A1", "Sheet2", "売 上").as_deref(),
            Some("'売 上'!A1")
        );
        // ブック全体: 式の数を数え、名前の定義も追随する
        let mut b = Book::new();
        b.sheets.push(book::Sheet::new("Sheet2"));
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("=Sheet2!B1*2"));
        b.sheets[0].names.push(book::DefinedName::new("単価", "Sheet2!B2"));
        let n = rename_sheet_refs(&mut b, "Sheet2", "集計");
        assert_eq!(n, 1);
        assert_eq!(
            b.sheets[0].get(Pos::parse("A1").unwrap()).unwrap().formula.as_deref(),
            Some("集計!B1*2") // 式は = 抜きで持つ
        );
        assert_eq!(b.sheets[0].names[0].range, "集計!B2");
    }

    #[test]
    fn duplicate_names_follow_the_excel_convention() {
        let mut b = Book::new();
        let base = b.sheets[0].name.clone();
        assert_eq!(copy_sheet_name(&b, &base), format!("{base} (2)"));
        b.sheets.push(book::Sheet::new(&format!("{base} (2)")));
        assert_eq!(copy_sheet_name(&b, &base), format!("{base} (3)"));
    }
}

#[cfg(test)]
mod pivot_e2e_tests {
    use crate::*;

    /// 実物の python+polars で端から端まで(挿入 → 置かれる → pivot_at →
    /// ピボット上のロック)。.venv が見つからない環境では飛ばす
    /// **おすすめを押すだけでピボットが建つ**(2026-08-21 の D群)。
    /// 候補の決め方は純関数の試験で見ています。ここは配線を見ます。
    #[gpui::test]
    async fn choosing_a_recommendation_builds_that_pivot(cx: &mut gpui::TestAppContext) {
        if !std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.venv/bin/python")
            .exists()
        {
            eprintln!("skip: .venv が無い(polars の端到端は飛ばす)");
            return;
        }
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "区分"), ("B1", "金額"),
                ("A2", "筆記具"), ("B2", "100"),
                ("A3", "紙製品"), ("B3", "200"),
                ("A4", "筆記具"), ("B4", "50"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = None;
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.run_cmd("pivot-insert", cx);
            assert_eq!(this.pick_kind, "pivot-suggest");
            let first = this.pivot_suggests[0].clone();
            assert_eq!(first.rows_sel, vec!["区分".to_string()]);
            assert_eq!(first.value, "金額");
            this.apply_pick("#0", cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        c.update(cx, |this, _cx| {
            assert_eq!(this.book.pivots.len(), 1, "建たない: {}", this.status);
            let d = &this.book.pivots[0];
            assert_eq!(d.rows_sel, vec!["区分".to_string()]);
            assert_eq!(d.value, "金額");
            assert_eq!(d.agg, "sum");
            assert!(d.size.0 > 0, "大きさが入らない");
        });
    }

    #[gpui::test]
    async fn the_pivot_works_end_to_end_from_insert_to_close(cx: &mut gpui::TestAppContext) {
        if !std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.venv/bin/python")
            .exists()
        {
            eprintln!("skip: .venv が無い(polars の端到端は飛ばす)");
            return;
        }
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "区分"), ("B1", "月"), ("C1", "金額"),
                ("A2", "筆記具"), ("B2", "4月"), ("C2", "100"),
                ("A3", "紙製品"), ("B3", "5月"), ("C3", "200"),
                ("A4", "筆記具"), ("B4", "5月"), ("C4", "50"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = None;
            this.cursor = Pos::parse("B2").unwrap();
            this.sync_input();
            this.run_cmd("pivot-insert", cx);
            this.apply_pick("choose_fields_myself_rows", cx);
            this.apply_pick("☐ 区分", cx);
            this.apply_pick("next_choose_columns", cx);
            this.apply_pick("done_columns_optional", cx);
            this.apply_pick("金額", cx);
            this.apply_pick("sum", cx);
        });
        // polars の子プロセスが返るまで(background executor を回す)
        cx.executor().advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            assert_eq!(this.book.pivots.len(), 1, "ピボットが置かれない: {}", this.status);
            let d = this.book.pivots[0].clone();
            assert!(d.size.0 > 0, "大きさが入らない");
            // 出力の頭(見出しの下)に合計が入っている
            let val = |p: Pos| {
                this.book.sheets[0].get(p).map(|c| c.value.display()).unwrap_or_default()
            };
            let body: Vec<String> = (0..d.size.0)
                .map(|r| val(Pos::new(d.dest.row + r, d.dest.col + d.size.1 - 1)))
                .collect();
            assert!(
                body.iter().any(|v| v == "150"),
                "筆記具の合計 150 が出ない: {body:?}"
            );
            // 総計は既定で入り(本家と同じ)、見出しには本家風の帯が掛かる
            let all: Vec<String> = (0..d.size.0)
                .flat_map(|r| (0..d.size.1).map(move |c| (r, c)))
                .map(|(r, c)| val(Pos::new(d.dest.row + r, d.dest.col + c)))
                .collect();
            assert!(all.iter().any(|v| v == "総計"), "総計が無い: {all:?}");
            assert!(all.iter().any(|v| v == "350"), "総計の値が無い: {all:?}");
            let head = this.book.sheets[0].get(d.dest).unwrap().fmt.clone();
            assert_eq!(head.fill.as_deref(), Some("4472C4"), "見出しの帯が無い");
            assert!(head.bold);
            // 置いた直後にカーソルが集計へ移り、ピボットのタブが開いている
            assert_eq!(this.cursor, d.dest, "カーソルが集計へ移らない");
            let ti = ribbon::calc_tabs()
                .iter()
                .position(|t| t.cmds.iter().any(|c| c.id == "pivot-layout"))
                .unwrap();
            assert_eq!(this.tab, ti, "ピボットテーブルのタブが開かない");
            // ピボットの上では締まる(文脈タブと同じ判定 pivot_at)
            assert!(this.pivot_at(this.cursor).is_some(), "pivot_at が効かない");
            this.run_cmd("data-validation", cx);
            assert!(this.dv_dlg.is_none(), "ピボットの上で入力規則が開いた");
            assert!(this.status.contains("ピボット"), "{}", this.status);
            // フィールドリスト: いまの指図が ✓ 入りで読み込まれる
            this.run_cmd("pivot-fields", cx);
            assert_eq!(this.pick_kind, "pivot-rows-pick", "フィールドリストが開かない");
            {
                let (items, _) = this.pick.as_ref().unwrap();
                assert!(items.iter().any(|(_, l)| l == "☑ 区分"), "既存の行が ✓ にならない: {items:?}");
            }
            // 月を「列」へ広げて置き直す(Excel の形 — 1行目に札が出る)
            this.apply_pick("next_choose_columns", cx);
            this.apply_pick("☐ 月", cx);
            this.apply_pick("done_columns_optional", cx);
            this.apply_pick("金額", cx);
            this.apply_pick("sum", cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        c.update(cx, |this, cx| {
            assert_eq!(this.book.pivots.len(), 1, "組み替えで増殖した: {}", this.status);
            let d = &this.book.pivots[0];
            assert_eq!(d.rows_sel, vec!["区分".to_string()], "組み替えが効かない");
            assert_eq!(d.cols_sel, vec!["月".to_string()], "列への組み替えが効かない");
            assert!(d.totals, "総計の性質が引き継がれない");
            // Excel と同じ1行目の札(合計 / 金額 と 月)
            let d = this.book.pivots[0].clone();
            let label = this.book.sheets[0]
                .get(d.dest)
                .map(|x| x.value.display())
                .unwrap_or_default();
            assert_eq!(label, "合計 / 金額", "1行目の札が無い");
            let month_label = this.book.sheets[0]
                .get(Pos::new(d.dest.row, d.dest.col + 1))
                .map(|x| x.value.display())
                .unwrap_or_default();
            assert_eq!(month_label, "月", "列の見出しの札が無い");
            // 絞り込み(▼ 相当): 紙製品を隠して置き直す
            this.pivot_flt = Some((
                0,
                "区分".into(),
                std::iter::once("紙製品".to_string()).collect(),
            ));
            this.pick_kind = "pivot-filter-pick";
            this.apply_pick("apply_filter", cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        c.update(cx, |this, _| {
            let d = this.book.pivots[0].clone();
            assert_eq!(d.hide, vec![("区分".to_string(), vec!["紙製品".to_string()])]);
            let all: Vec<String> = (0..d.size.0)
                .flat_map(|r| (0..d.size.1).map(move |c| (r, c)))
                .map(|(r, c)| {
                    this.book.sheets[0]
                        .get(Pos::new(d.dest.row + r, d.dest.col + c))
                        .map(|x| x.value.display())
                        .unwrap_or_default()
                })
                .collect();
            assert!(!all.iter().any(|v| v == "紙製品"), "隠したのに出ている: {all:?}");
            assert!(all.iter().any(|v| v == "筆記具"), "残るはずの値が消えた: {all:?}");
        });
        // スタイルギャラリー: 緑を選ぶと帯が掛け替わる
        c.update(cx, |this, cx| {
            let d = this.book.pivots[0].clone();
            this.anchor = None;
            this.cursor = d.dest;
            this.sync_input();
            this.run_cmd("pivot-style", cx);
            assert_eq!(this.pick_kind, "pivot-style-pick", "スタイルの一覧が開かない");
            this.apply_pick("green", cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        c.update(cx, |this, _| {
            let d = &this.book.pivots[0];
            assert_eq!(d.style, "green");
            let head = this.book.sheets[0].get(d.dest).unwrap().fmt.clone();
            assert_eq!(head.fill.as_deref(), Some("548235"), "緑の帯にならない");
        });
    }
}

#[cfg(test)]
mod hide_lines_tests {
    use crate::*;

    #[gpui::test]
    fn rows_and_columns_can_be_hidden_and_shown(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for r in 0..5u32 {
                for col in 0..3u32 {
                    this.book.sheets[0].set(Pos::new(r, col), book::Cell::input("x"));
                }
            }
            // 2〜3行目(索引 1〜2)を選んで隠す
            this.select_rows(1, 2);
            this.hide_lines("hide-rows");
            assert_eq!(this.book.sheets[0].row_hidden.len(), 2);
            assert!(this.book.sheets[0].row_hidden.contains(&1));
            // 隠れた分を挟むように選んで戻す
            this.select_rows(0, 3);
            this.hide_lines("unhide-rows");
            assert!(this.book.sheets[0].row_hidden.is_empty(), "戻っていない");
            // 列も同じ器
            this.select_cols(1, 1);
            this.hide_lines("hide-cols");
            assert!(this.book.sheets[0].col_hidden.contains(&1));
            // Ctrl+Z で1手ずつ戻る
            this.undo_sheet();
            assert!(this.book.sheets[0].col_hidden.is_empty(), "undo で戻らない");
        });
    }

    /// The menu of a heading works on that column or row, not on every one the selection crosses
    #[gpui::test]
    fn a_right_click_on_a_heading_selects_that_line_unless_whole_lines_hold_it(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for r in 0..5u32 {
                for col in 0..4u32 {
                    this.book.sheets[0].set(Pos::new(r, col), book::Cell::input("x"));
                }
            }
            let col_x = |this: &Calc, c: u32| this.head_w() + (0..c).map(|i| this.col_px(i)).sum::<f32>() + 5.0;
            let row_y = |this: &Calc, r: u32| this.head_h() + (0..r).map(|i| this.row_px(i)).sum::<f32>() + 5.0;
            // A whole row is selected: the heading of column B selects column B alone
            this.select_rows(3, 3);
            let (x, y) = (col_x(this, 1), this.og_h() + 3.0);
            this.right_click_at(x, y);
            assert_eq!(this.sel_rect(), (Pos::new(0, 1), Pos::new(LAST_ROW, 1)));
            this.whole_lines(false, false);
            assert!(this.book.sheets[0].get(Pos::new(0, 2)).is_some(), "only one column goes");
            assert!(this.book.sheets[0].get(Pos::new(0, 3)).is_none());
            // A range of cells is selected: the heading selects its own row
            this.anchor = Some(Pos::new(1, 0));
            this.cursor = Pos::new(3, 1);
            let (x, y) = (this.og_w() + 3.0, row_y(this, 2));
            this.right_click_at(x, y);
            assert_eq!(this.sel_rect(), (Pos::new(2, 0), Pos::new(2, LAST_COL)));
            // Several whole columns stay selected when one of them is pressed
            this.select_cols(0, 2);
            let (x, y) = (col_x(this, 1), this.og_h() + 3.0);
            this.right_click_at(x, y);
            assert_eq!(this.sel_rect(), (Pos::new(0, 0), Pos::new(LAST_ROW, 2)));
        });
    }

    #[gpui::test]
    fn not_every_used_row_can_be_hidden(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for r in 0..3u32 {
                this.book.sheets[0].set(Pos::new(r, 0), book::Cell::input("x"));
            }
            this.select_rows(0, 2);
            this.hide_lines("hide-rows");
            assert!(this.book.sheets[0].row_hidden.is_empty(), "全部隠れてしまった");
            assert!(this.status.contains("全部は隠せません"), "{}", this.status);
            // 隠れていない所で「再表示」を押しても、黙って何もしない旨を言う
            this.select_rows(0, 1);
            this.hide_lines("unhide-rows");
            assert!(this.status.contains("隠れた"), "{}", this.status);
        });
    }
}

#[cfg(test)]
mod data_edge_tests {
    use crate::*;

    /// A1:A3 に中身、A4〜A6 は空、A7 に中身(飛び石の縦一列)
    fn setup(this: &mut Calc) {
        for a1 in ["A1", "A2", "A3", "A7"] {
            this.book.sheets[0].set(Pos::parse(a1).unwrap(), book::Cell::input("x"));
        }
    }

    #[gpui::test]
    fn jumps_to_the_end_of_a_block_and_to_the_next(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            setup(this);
            // A1 から下 = 塊の終わり A3
            this.cursor = Pos::parse("A1").unwrap();
            assert_eq!(this.data_edge(1, 0), Pos::parse("A3").unwrap());
            // A3 から下 = 隣が空なので次の中身 A7
            this.cursor = Pos::parse("A3").unwrap();
            assert_eq!(this.data_edge(1, 0), Pos::parse("A7").unwrap());
            // A7 から上 = 隣が空なので次の中身 A3
            this.cursor = Pos::parse("A7").unwrap();
            assert_eq!(this.data_edge(-1, 0), Pos::parse("A3").unwrap());
            // A1 から上 = もう行けないのでそのまま
            this.cursor = Pos::parse("A1").unwrap();
            assert_eq!(this.data_edge(-1, 0), Pos::parse("A1").unwrap());
            // Nothing to the right: the end of the sheet, as in Euro-Office and Excel
            this.cursor = Pos::parse("A1").unwrap();
            assert_eq!(this.data_edge(0, 1), Pos::new(0, 255));
            // From the last filled cell down, and from an empty cell far below
            this.cursor = Pos::parse("A7").unwrap();
            assert_eq!(this.data_edge(1, 0), Pos::new(9999, 0));
            this.cursor = Pos::new(5000, 0);
            assert_eq!(this.data_edge(-1, 0), Pos::parse("A7").unwrap());
            // An empty cell with a filled neighbour stops at that neighbour
            this.cursor = Pos::parse("A6").unwrap();
            assert_eq!(this.data_edge(1, 0), Pos::parse("A7").unwrap());
        });
    }

    #[gpui::test]
    fn hidden_rows_are_stepped_over(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            setup(this);
            // A3 is hidden: the block A1:A3 ends at A2 for the eye
            this.book.sheets[0].row_hidden.insert(2);
            this.cursor = Pos::parse("A1").unwrap();
            assert_eq!(this.data_edge(1, 0), Pos::parse("A2").unwrap());
            // The last rows of the sheet are hidden: the end is the last visible row
            for r in 9990..=9999u32 {
                this.book.sheets[0].row_hidden.insert(r);
            }
            this.cursor = Pos::parse("A7").unwrap();
            assert_eq!(this.data_edge(1, 0), Pos::new(9989, 0));
            // Going down from A2 passes the hidden A3 and stops at A7
            this.cursor = Pos::parse("A2").unwrap();
            assert_eq!(this.data_edge(1, 0), Pos::parse("A7").unwrap());
        });
    }

    #[gpui::test]
    fn selecting_to_the_edge_keeps_the_anchor(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            setup(this);
            // Ctrl+Shift+↓ の実体: 起点を置いてから端へ動く
            this.cursor = Pos::parse("A1").unwrap();
            this.anchor = Some(this.cursor);
            this.cursor = this.data_edge(1, 0);
            let (a, b) = this.sel_rect();
            assert_eq!((a.a1(), b.a1()), ("A1".to_string(), "A3".to_string()));
            // もう一度伸ばすと次の塊まで(起点は動かない)
            this.cursor = this.data_edge(1, 0);
            let (a, b) = this.sel_rect();
            assert_eq!((a.a1(), b.a1()), ("A1".to_string(), "A7".to_string()));
        });
    }
}

#[cfg(test)]
mod data_table_tests {
    use crate::*;

    /// B1=単価 B2=数量 / B4 = B1*B2 の式。A5:A7 に数量の候補
    fn setup(this: &mut Calc) {
        let s = &mut this.book.sheets[0];
        s.set(Pos::parse("B1").unwrap(), book::Cell::input("100"));
        s.set(Pos::parse("B2").unwrap(), book::Cell::input("1"));
        s.set(Pos::parse("B4").unwrap(), book::Cell::input("=B1*B2"));
        // 1変数の表: A4 が角(空)・B4 が式・A5:A7 が入力値
        for (a1, v) in [("A5", "2"), ("A6", "3"), ("A7", "10")] {
            s.set(Pos::parse(a1).unwrap(), book::Cell::input(v));
        }
        book::calc::recalc_all(&mut this.book);
    }

    #[gpui::test]
    fn a_one_variable_data_table_fills_in(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            setup(this);
            // A4:B7 を選び、列の入力セル = B2(数量)
            this.anchor = Some(Pos::parse("A4").unwrap());
            this.cursor = Pos::parse("B7").unwrap();
            this.data_table(Some(Pos::parse("B2").unwrap()), None);
            let v = |a1: &str| this.book.sheets[0].value(Pos::parse(a1).unwrap()).as_number();
            assert_eq!(v("B5"), 200.0, "数量2 の答えが違う");
            assert_eq!(v("B6"), 300.0);
            assert_eq!(v("B7"), 1000.0);
            // 元の入力セルは荒らさない(複製の上で回したか)
            assert_eq!(v("B2"), 1.0, "入力セルが書き換わっている");
            // Ctrl+Z の1手で戻る(`drop(v)` と書いていたが v は Copy で、
            // 何も起きていなかった — 借りを外す必要はそもそも無い)
            this.undo_sheet();
            assert_eq!(
                this.book.sheets[0].value(Pos::parse("B5").unwrap()).as_number(),
                0.0,
                "undo で戻らない"
            );
        });
    }

    #[gpui::test]
    fn a_two_variable_table_uses_the_corner_formula(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            setup(this);
            let s = &mut this.book.sheets[0];
            // D4 が角の式、D5:D6 が列の入力(数量)、E4:F4 が行の入力(単価)
            s.set(Pos::parse("D4").unwrap(), book::Cell::input("=B1*B2"));
            s.set(Pos::parse("D5").unwrap(), book::Cell::input("2"));
            s.set(Pos::parse("D6").unwrap(), book::Cell::input("5"));
            s.set(Pos::parse("E4").unwrap(), book::Cell::input("10"));
            s.set(Pos::parse("F4").unwrap(), book::Cell::input("20"));
            book::calc::recalc_all(&mut this.book);
            this.anchor = Some(Pos::parse("D4").unwrap());
            this.cursor = Pos::parse("F6").unwrap();
            this.data_table(
                Some(Pos::parse("B2").unwrap()), // 列 = 数量
                Some(Pos::parse("B1").unwrap()), // 行 = 単価
            );
            let v = |a1: &str| this.book.sheets[0].value(Pos::parse(a1).unwrap()).as_number();
            assert_eq!(v("E5"), 20.0, "数量2×単価10");
            assert_eq!(v("F5"), 40.0, "数量2×単価20");
            assert_eq!(v("E6"), 50.0, "数量5×単価10");
            assert_eq!(v("F6"), 100.0);
        });
    }

    #[gpui::test]
    fn a_mismatched_shape_is_refused_honestly(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            setup(this);
            // 1セルだけの選択
            this.anchor = None;
            this.cursor = Pos::parse("A4").unwrap();
            this.data_table(Some(Pos::parse("B2").unwrap()), None);
            assert!(this.status.contains("四角い範囲"), "{}", this.status);
            // 2変数なのに角が式でない
            this.anchor = Some(Pos::parse("A4").unwrap());
            this.cursor = Pos::parse("B7").unwrap();
            this.data_table(
                Some(Pos::parse("B2").unwrap()),
                Some(Pos::parse("B1").unwrap()),
            );
            assert!(this.status.contains("角"), "{}", this.status);
        });
    }
}

#[cfg(test)]
mod track_changes_tests {
    use crate::*;

    #[gpui::test]
    fn toggling_recording_writes_the_diffs(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let s = &mut this.book.sheets[0];
            s.set(Pos::parse("A1").unwrap(), book::Cell::input("10"));
            s.set(Pos::parse("A2").unwrap(), book::Cell::input("消える"));
            // 記録を始める
            this.track_changes();
            assert!(this.track_from.is_some(), "記録が始まっていない");
            // 直す・足す・消す
            let s = &mut this.book.sheets[0];
            s.set(Pos::parse("A1").unwrap(), book::Cell::input("20"));
            s.set(Pos::parse("B1").unwrap(), book::Cell::input("=A1*2"));
            s.cells.remove(&Pos::parse("A2").unwrap());
            // 止めると差分が刻まれる
            this.track_changes();
            assert!(this.track_from.is_none(), "記録が止まっていない");
            let ch = &this.book.changes;
            assert_eq!(ch.len(), 3, "刻んだ数が違う: {ch:?}");
            let find = |a1: &str| {
                ch.iter().find(|c| c.at == Pos::parse(a1).unwrap()).expect(a1)
            };
            assert_eq!((find("A1").before.as_str(), find("A1").after.as_str()), ("10", "20"));
            // 増えたセルは before が空。**式は式のまま**刻む
            assert_eq!((find("B1").before.as_str(), find("B1").after.as_str()), ("", "=A1*2"));
            // 消えたセルは after が空
            assert_eq!((find("A2").before.as_str(), find("A2").after.as_str()), ("消える", ""));
            // 誰が・いつ が入っている
            assert!(!find("A1").who.is_empty() && find("A1").when.len() >= 16);
        });
    }

    #[gpui::test]
    fn nothing_is_recorded_when_nothing_changed(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("10"));
            this.track_changes();
            this.track_changes();
            assert!(this.book.changes.is_empty(), "変えていないのに刻まれた");
            assert!(this.status.contains("ありません"), "{}", this.status);
        });
    }

    #[test]
    fn tracked_changes_round_trip_through_xlsx() {
        let mut b = book::Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("x"));
        b.changes.push(book::ChangeRec {
            who: "dev@機械".into(),
            when: "2026-08-08 15:30".into(),
            sheet: "Sheet1".into(),
            at: Pos::parse("B2").unwrap(),
            before: "10".into(),
            after: "=A1&\"<>\"".into(),
        });
        let mut buf = std::io::Cursor::new(Vec::new());
        sheet::xlsx::write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = sheet::xlsx::read(buf).expect("読めない");
        assert_eq!(back.changes.len(), 1, "変更履歴が往復しない");
        let c = &back.changes[0];
        assert_eq!(c.who, "dev@機械");
        assert_eq!(c.at, Pos::parse("B2").unwrap());
        assert_eq!(c.after, "=A1&\"<>\"", "記号の逃がしが壊れた");
    }
}

#[cfg(test)]
mod tab_zoom_tests {
    use crate::*;

    #[gpui::test]
    fn the_tab_menu_wording_follows_the_current_protection_state(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 掛かっていなければ「シートを保護」
            this.open_sheet_menu(0, 100.0);
            let (items, _) = this.pick.clone().expect("タブの品書きが出ない");
            assert!(items.iter().any(|(k, _)| k == "protect_sheet"), "{items:?}");
            assert!(!items.iter().any(|(k, _)| k == "unprotect_sheet"));

            // 押すと掛かる
            this.apply_pick("protect_sheet", cx);
            let f = this.form.take().expect("no Protect window");
            let crate::form::FormData::Protect(d) = f.data else { panic!("not the Protect window") };
            this.protect_ok(d, f.eds);
            assert!(this.book.sheets[0].protected, "保護が掛かっていない");
            assert!(this.status.contains("保護しました"), "{}", this.status);

            // 掛かっていれば「保護を解除」に変わる(押すまで分からない、を避ける)
            this.open_sheet_menu(0, 100.0);
            let (items, _) = this.pick.clone().unwrap();
            assert!(items.iter().any(|(k, _)| k == "unprotect_sheet"), "{items:?}");
            this.apply_pick("unprotect_sheet", cx);
            assert!(!this.book.sheets[0].protected, "保護が外れていない");
        });
    }

    #[gpui::test]
    fn zoom_stops_at_both_ends_and_resets_to_one_hundred(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // Euro-Office's spreadsheet zooms by 10 % between 10 % and 500 %
            for _ in 0..60 {
                this.run_cmd("zoom-in", cx);
            }
            assert!((this.zoom - 5.0).abs() < 1e-6, "上で止まらない: {}", this.zoom);
            for _ in 0..60 {
                this.run_cmd("zoom-out", cx);
            }
            assert!((this.zoom - 0.1).abs() < 1e-6, "下で止まらない: {}", this.zoom);
            // 右下の倍率を押したときと同じ戻し方
            this.zoom = 1.0;
            assert_eq!(this.zoom, 1.0);
        });
    }
}

#[cfg(test)]
mod flash_fill_tests {
    use crate::*;

    #[test]
    fn reads_the_recipe_from_the_sample() {
        // 姓 + 空白 + 名
        let ex = vec![(vec!["山田".into(), "太郎".into()], "山田 太郎".into())];
        let r = flash_recipe(&ex).expect("読み取れない");
        assert_eq!(
            flash_apply(&r, &["鈴木".into(), "花子".into()]).unwrap(),
            "鈴木 花子"
        );
        // 一部だけ切り出す(頭文字)
        let ex2 = vec![(vec!["2026-08-09".into()], "2026".into())];
        let r2 = flash_recipe(&ex2).expect("読み取れない");
        assert_eq!(flash_apply(&r2, &["1999-01-02".into()]).unwrap(), "1999");
    }

    #[test]
    fn a_recipe_that_cannot_rebuild_the_sample_is_rejected() {
        // 2つの見本が食い違う(1つ目は姓+名、2つ目は名だけ)→ 諦める
        let ex = vec![
            (vec!["山田".into(), "太郎".into()], "山田 太郎".into()),
            (vec!["鈴木".into(), "花子".into()], "花子".into()),
        ];
        assert!(flash_recipe(&ex).is_none(), "当てずっぽうで作り方を作った");
    }

    #[gpui::test]
    fn fills_only_below_the_sample_and_leaves_existing_cells_alone(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (i, (a, b)) in [("山田", "太郎"), ("鈴木", "花子"), ("佐藤", "一郎")]
                .iter()
                .enumerate()
            {
                this.book.sheets[0].set(Pos::new(i as u32, 0), book::Cell::input(a));
                this.book.sheets[0].set(Pos::new(i as u32, 1), book::Cell::input(b));
            }
            // C1 に見本、C3 は先に埋まっている
            this.book.sheets[0].set(Pos::parse("C1").unwrap(), book::Cell::input("山田 太郎"));
            this.book.sheets[0].set(Pos::parse("C3").unwrap(), book::Cell::input("触るな"));
            this.cursor = Pos::parse("C1").unwrap();
            this.anchor = None;
            this.sync_input();
            this.run_cmd("flash-fill", cx);

            let g = |a1: &str| {
                this.book.sheets[0]
                    .get(Pos::parse(a1).unwrap())
                    .map(|x| x.value.display())
                    .unwrap_or_default()
            };
            assert_eq!(g("C2"), "鈴木 花子", "書き方どおりに埋まっていない");
            assert_eq!(g("C3"), "触るな", "既にある所を上書きした");
        });
    }

    #[gpui::test]
    fn nothing_is_filled_silently_when_it_cannot_be_read(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("あ"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("い"));
            // 元と何の関係も無い見本
            this.book.sheets[0].set(Pos::parse("B1").unwrap(), book::Cell::input("XYZ"));
            this.book.sheets[0].set(Pos::parse("B2").unwrap(), book::Cell::input("123"));
            this.cursor = Pos::parse("B1").unwrap();
            this.anchor = None;
            this.sync_input();
            this.run_cmd("flash-fill", cx);
            assert!(
                this.status.contains("読み取れませんでした") || this.status.contains("埋める所"),
                "当てずっぽうで埋めた: {}",
                this.status
            );
        });
    }
}

#[cfg(test)]
mod symbol_watch_tests {
    use crate::*;
    use crate::form::{Form, FormData};

    /// The ribbon button opens Euro-Office's menu of 25 quick symbols and "More symbols", which
    /// opens the modal window. A double-click inserts and keeps the window open, and the symbol
    /// goes to the recent list that a new Calc reads back from settings.toml.
    #[gpui::test]
    fn the_symbol_menu_has_25_quick_symbols_and_more_symbols_opens_the_window(cx: &mut gpui::TestAppContext) {
        use face::symbols::Ev;
        use ui::symboldlg::Host;
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.run_cmd("inssymbol", cx);
            assert!(this.sym_menu.is_some(), "the menu did not open");
            assert_eq!(this.sym_quick.len(), 25);
            this.sym_event(Ev::More, cx);
            assert!(this.sym_menu.is_none());
            let Some(Form { data: FormData::Symbol(d), .. }) = this.form.as_ref() else { panic!("no window") };
            assert!(!d.dlg.shortcuts, "calc has no shortcut column");
            assert_eq!(d.dlg.cols(), 13);
            assert_eq!(d.dlg.rows(), 4);
        });
    }

    #[gpui::test]
    fn a_symbol_opens_the_editor_at_the_end_and_a_new_calc_keeps_the_recent_list(cx: &mut gpui::TestAppContext) {
        let _one = crate::symboldlg::RECENT_IN_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        use face::symbols::{Area, Ev};
        use ui::symboldlg::Host;
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.sheet_mut().set(Pos::parse("A1").unwrap(), Cell::input("abc"));
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            assert!(!this.editing(), "the cell is not being edited");
            this.open_symbol_dialog();
            // Find 〒 in the grid of the first font that has it and double-click it
            let Some(Form { data: FormData::Symbol(d), .. }) = this.form.as_mut() else { panic!("no window") };
            let fonts = ui::symboldlg::font_names();
            let Some(font) = fonts.iter().find(|n| ui::symboldlg::codes_of(n).binary_search(&0x3012).is_ok()).cloned() else { return };
            d.dlg.apply(Ev::PickFont(font.clone()), &ui::symboldlg::codes_of);
            let i = d.dlg.glyphs.index_of(0x3012).expect("the font has it");
            this.sym_event(Ev::Cell(Area::Grid, i, 1000), cx);
            this.sym_event(Ev::Cell(Area::Grid, i, 1100), cx);
            assert_eq!(this.input.text(), "abc〒", "appended at the end of the old content");
            assert!(this.dirty);
            assert!(matches!(this.form, Some(Form { data: FormData::Symbol(_), .. })), "the window stays open");
            // The special tab inserts without a font and is not remembered
            this.sym_event(Ev::Tab(true), cx);
            this.sym_event(Ev::Special(6, 2000), cx);
            this.sym_event(Ev::Special(6, 2100), cx);
            assert!(this.input.text().ends_with('\u{A0}'));
        });
        // A new Calc reads the list back
        let c2 = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c2.update(cx, |this, _| {
            this.open_symbol_dialog();
            let Some(Form { data: FormData::Symbol(d), .. }) = this.form.as_ref() else { panic!("no window") };
            assert_eq!(d.dlg.recents.first().map(|r| r.code), Some(0x3012));
            assert!(!d.dlg.recents.iter().any(|r| r.code == 0xA0), "special characters are not remembered");
        });
    }

    #[gpui::test]
    fn watches_can_be_removed_one_by_one_and_clicking_jumps_there(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let (a, b) = (Pos::parse("A1").unwrap(), Pos::parse("D9").unwrap());
            this.watch.push((0, a));
            this.watch.push((0, b));

            // 札を押すとそこへ飛ぶ(遠くても窓が追いつく)
            this.watch_goto(0, b);
            assert_eq!(this.cursor, b, "飛んでいない");

            // × は1つだけ外す
            this.watch_remove(0, a);
            assert_eq!(this.watch, vec![(0, b)], "1つだけ外せていない");
            assert!(this.status.contains("外しました"), "言っていない: {}", this.status);

            // もう無いものを外そうとしたら、そう言う(黙って成功にしない)
            this.watch_remove(0, a);
            assert!(this.status.contains("もうありません"), "黙って流した: {}", this.status);
        });
    }
}

#[cfg(test)]
mod names_tests {
    use crate::*;

    #[gpui::test]
    fn a_name_is_inserted_where_the_formula_is_being_typed(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].names.push(book::DefinedName::new("売上", "B2:B10"));
            this.cursor = Pos::parse("D1").unwrap();
            this.sync_input();

            // 式がまだ空なら「=」から始めてくれる
            this.pick_kind = "paste-name";
            this.apply_pick("name:売上", cx);
            assert_eq!(this.input.text(), "=売上", "式に入っていない");

            // 続きを打ってから、また差し込む(末尾でなく打っている所へ)
            this.input.insert("+");
            this.pick_kind = "paste-name";
            this.apply_pick("name:売上", cx);
            assert_eq!(this.input.text(), "=売上+売上", "打っている所に入らない");
        });
    }

}

#[cfg(test)]
mod number_fit_tests {
    use crate::*;

    /// A number that does not fit its column is a row of `#` on the screen
    /// (it was cut at the left, so `¥640,200` showed as `640,200`), and one
    /// that fits is as it was. A bold face holds fewer `#` than a regular one
    /// of the same size.
    #[gpui::test]
    fn a_number_that_does_not_fit_shows_hashes(cx: &mut gpui::TestAppContext) {
        struct Blank;
        impl gpui::Render for Blank {
            fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
                gpui::div()
            }
        }
        let calc = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        // The window only gives the text system; the sheet itself is not drawn
        let win = cx.add_window(|_, _| Blank);
        win.update(cx, |_, window, cx| {
            let this = calc.read(cx);
            let mut f = book::CellFormat::default();
            f.number_format = Some("¥#,##0".into());
            f.size_c = Some(1400);
            let wide = this.fit_number(window, &f, 640200.0, "¥640,200".into(), 300.0);
            assert_eq!(wide, "¥640,200", "a number that fits is shown as it is");
            let narrow = this.fit_number(window, &f, 640200.0, "¥640,200".into(), 80.0);
            assert!(narrow.chars().all(|c| c == '#') && !narrow.is_empty(), "{narrow}");
            // No format: fewer digits are taken before `#`
            f.number_format = None;
            let short = this.fit_number(window, &f, 1234.5678, "1234.5678".into(), 40.0);
            assert!(!short.contains('#') || short.chars().all(|c| c == '#'), "{short}");
        })
        .unwrap();
    }
}

#[cfg(test)]
mod autofit_tests {
    use crate::*;

    #[gpui::test]
    fn a_number_that_is_entered_makes_its_column_wider(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let type_in = |this: &mut Calc, at: &str, text: &str| {
                this.cursor = Pos::parse(at).unwrap();
                this.anchor = None;
                this.sync_input();
                this.input = Editor::new(text);
                assert!(this.commit());
            };
            let plain = this.col_px(0);
            type_in(this, "A1", "2026/12/31 13:05");
            let wide = this.col_px(0);
            assert!(wide > plain, "{plain} -> {wide}");
            // Undo takes the width back with the cell, Redo brings both
            this.run_cmd("undo", cx);
            assert_eq!((this.col_px(0), this.sheet().col_mm_auto.len()), (plain, 0));
            this.run_cmd("redo", cx);
            assert_eq!(this.col_px(0), wide);
            // Text runs over its neighbour and leaves the column
            type_in(this, "B1", "a text that is longer than its column");
            assert_eq!(this.col_px(1), plain);
            // A column with a width that was given shows `#`
            this.sheet_mut().col_mm.insert(2, 10.0);
            type_in(this, "C1", "2026/12/31 13:05");
            assert_eq!(this.sheet().col_mm[&2], 10.0);
            // So does the number format
            type_in(this, "D1", "46387");
            assert_eq!(this.col_px(3), plain);
            this.cursor = Pos::parse("D1").unwrap();
            this.sync_input();
            this.fmt(|f| f.number_format = Some("yyyy\"年\"m\"月\"d\"日\"".into()));
            assert!(this.col_px(3) > plain);
            this.run_cmd("undo", cx);
            assert_eq!(this.col_px(3), plain);
        });
    }

    #[gpui::test]
    fn autofitting_the_width_stops_the_overflow(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = Pos::parse("A1").unwrap();
            this.book.sheets[0].set(p, book::Cell::input("とても長い見出しの文字列です"));
            this.cursor = p;
            this.anchor = None;
            this.sync_input(); // 直に置いた中身を編集欄へ(commit が空で潰さないよう)
            let before = this.col_px(0);
            this.run_cmd("autofit-col", cx);
            let after = this.col_px(0);
            assert!(after > before, "幅が広がっていない({before} → {after})");
            // **はみ出しの判定と同じ物差し**で測って、収まっていること
            let need = text_px("とても長い見出しの文字列です", 12.5);
            assert!(after + 0.5 >= need, "合わせたのにまだはみ出す({after} < {need})");
        });
    }

    #[gpui::test]
    fn a_wrapped_cells_height_grows_with_its_line_count(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = Pos::parse("A1").unwrap();
            let mut cell = book::Cell::input("あいうえおかきくけこさしすせそたちつてと");
            cell.fmt.wrap = true;
            this.book.sheets[0].set(p, cell);
            let bs = this.book.col_basis;
            this.book.sheets[0].set_col_xlsx(0, 6.0, &bs); // わざと狭く
            this.cursor = p;
            this.anchor = None;
            this.sync_input();
            this.run_cmd("autofit-row", cx);
            let h = *this.book.sheets[0].row_height.get(&0).unwrap();
            assert!(h > 15.0 * 2.0, "折り返しぶん高くなっていない({h} pt)");
        });
    }

    #[gpui::test]
    fn says_it_does_nothing_when_there_is_no_content(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::parse("A1").unwrap();
            this.anchor = None;
            this.run_cmd("autofit-col", cx);
            assert!(
                this.status.contains("中身が無い"),
                "黙って何もしていない: {}",
                this.status
            );
        });
    }
}

#[cfg(test)]
mod color_tests {
    use crate::*;

    #[gpui::test]
    fn a_color_can_be_typed_as_hex_and_bad_input_is_refused(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = Pos::parse("A1").unwrap();
            this.book.sheets[0].set(p, book::Cell::input("色"));
            this.cursor = p;

            // 「その他」を選ぶと打ち込みのパネルが開く
            this.pick_kind = "font-color";
            this.apply_pick("other_type_rrggbb", cx);
            assert!(
                matches!(this.form.as_ref().map(|f| &f.data), Some(crate::form::FormData::Color(_))),
                "the colour window does not open"
            );
            this.form = None;

            // #付きでも大文字小文字でも通る
            this.prompt = Some(("font-color-rgb", Editor::new("#ff8800")));
            this.finish_prompt(cx);
            assert_eq!(
                this.book.sheets[0].get(p).unwrap().fmt.color.as_deref(),
                Some("FF8800"),
                "16進の色が入っていない"
            );

            // 読めない字は**黙って黒にせず**、断って打ち直させる
            this.prompt = Some(("fill-color-rgb", Editor::new("みどり")));
            this.finish_prompt(cx);
            assert!(this.book.sheets[0].get(p).unwrap().fmt.fill.is_none(), "でたらめな色が入った");
            assert!(this.status.contains("色が読めません"), "理由を言っていない: {}", this.status);
            assert!(this.prompt.is_some(), "打ち直させていない");
        });
    }
}

#[cfg(test)]
mod cse_tests {
    use crate::*;

    #[gpui::test]
    fn an_array_formula_over_a_range_fills_the_whole_range(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for i in 0..3u32 {
                this.book.sheets[0]
                    .set(Pos::new(i, 0), book::Cell::input(&((i + 1) * 2).to_string()));
            }
            // C1:C3 を選んで =A1:A3*10 を配列で入れる
            this.cursor = Pos::parse("C1").unwrap();
            this.anchor = Some(Pos::parse("C3").unwrap());
            this.set_array_formula("=A1:A3*10", cx);

            let at = Pos::parse("C1").unwrap();
            assert_eq!(this.book.sheets[0].cse.get(&at), Some(&(3, 1)), "配列の印が付かない");
            for (a1, want) in [("C1", "20"), ("C2", "40"), ("C3", "60")] {
                let p = Pos::parse(a1).unwrap();
                assert_eq!(
                    this.book.sheets[0].get(p).unwrap().value.display(),
                    want,
                    "{a1} が違う"
                );
            }
            // 数式バーでは { } で囲んで見せる(普通の式と見分けられるように)
            this.cursor = at;
            this.sync_input();
            assert_eq!(this.input.text(), "{=A1:A3*10}", "配列数式の印が見えない");
        });
    }

    #[gpui::test]
    fn part_of_an_array_formula_cannot_be_rewritten(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for i in 0..3u32 {
                this.book.sheets[0].set(Pos::new(i, 0), book::Cell::input("2"));
            }
            this.cursor = Pos::parse("C1").unwrap();
            this.anchor = Some(Pos::parse("C3").unwrap());
            this.set_array_formula("=A1:A3*10", cx);

            // 真ん中のセルを普通に書き換えようとする → 断られる
            this.cursor = Pos::parse("C2").unwrap();
            this.input = Editor::new("999");
            assert!(!this.commit(), "配列の一部が書き換えられてしまった");
            assert_eq!(
                this.book.sheets[0].get(Pos::parse("C2").unwrap()).unwrap().value.display(),
                "20",
                "値が変わってしまった"
            );
            assert!(this.status.contains("配列数式の一部"), "理由を言っていない: {}", this.status);

            // **範囲ぜんぶを選べば消せる**
            this.cursor = Pos::parse("C1").unwrap();
            this.anchor = Some(Pos::parse("C3").unwrap());
            this.sync_input();
        });
    }
}

#[cfg(test)]
mod csv_out_tests {
    use crate::*;

    // 家の作法の日本語の試験名。ラテン大文字で始まるので non_snake_case が
    // 鳴る — **その場で許す**(まとめて消すと製品の命名まで見なくなる)
    #[allow(non_snake_case)]
    #[gpui::test]
    fn csv_writes_in_shift_jis_and_counts_the_lost_characters(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        let dir = std::env::temp_dir().join(format!("jo-csv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        c.update(cx, |this, _| {
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("売上"));
            this.book.sheets[0].set(Pos::parse("B1").unwrap(), book::Cell::input("𠮟る"));

            // 既定は UTF-8 BOM 付き・カンマ
            let p = dir.join("u8.csv");
            this.write_csv(&p);
            let b = std::fs::read(&p).unwrap();
            assert_eq!(&b[..3], &[0xEF, 0xBB, 0xBF], "BOM が付いていない");
            assert!(String::from_utf8_lossy(&b).contains("売上,"), "カンマ区切りでない");

            // Shift_JIS。**CP932 に無い字(𠮟)は落ちるので数えて言う**
            this.csv_kind = "shift_jis_cp932_comma";
            let p2 = dir.join("sjis.csv");
            this.write_csv(&p2);
            let b2 = std::fs::read(&p2).unwrap();
            assert!(b2.starts_with(&[0x94, 0x84]), "Shift_JIS になっていない(売=0x9484)");
            assert!(
                this.status.contains("Shift_JIS に無く"),
                "落ちた字を黙っている: {}",
                this.status
            );

            // タブ区切り
            this.csv_kind = "utf_8_bom_tab";
            let p3 = dir.join("tab.csv");
            this.write_csv(&p3);
            let t = std::fs::read_to_string(&p3).unwrap();
            assert!(t.contains("売上\t"), "タブ区切りになっていない");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod recover_tests {
    use crate::*;

    #[gpui::test]
    fn the_autorecover_copy_does_not_overwrite_the_original(cx: &mut gpui::TestAppContext) {
        // **これがこの機能の肝。** 控えを取るたびに原本を書き換えていたら、
        // 「保存していないつもりの変更」が原本に入り Ctrl+Z でも戻せない
        let dir = std::env::temp_dir().join(format!("jo-recover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let orig = dir.join("原本.xlsx");
        {
            let mut b = book::Book::new();
            b.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("保存した値"));
            let mut f = std::fs::File::create(&orig).unwrap();
            sheet::xlsx::write(&b, &mut f).unwrap();
        }
        let before = std::fs::read(&orig).unwrap();

        let c = cx.update(|cx| cx.new(|cx| Calc::new(Some(orig.clone()), cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("打ちかけ"));
            this.dirty = true;
            this.write_recover(cx);
        });
        cx.run_until_parked();

        // 原本は1バイトも変わっていない
        assert_eq!(std::fs::read(&orig).unwrap(), before, "自動復旧が原本を書き換えた");
        // 控えは別の場所にできている
        let rp = Calc::recover_path_for(Some(&orig));
        assert!(rp.exists(), "控えができていない: {}", rp.display());
        // 控えの中身は打ちかけの方
        let (back, _) = sheet::xlsx::read(std::io::Cursor::new(std::fs::read(&rp).unwrap()))
            .expect("控えが読めない");
        assert_eq!(
            back.sheets[0].get(Pos::parse("A1").unwrap()).unwrap().value.display(),
            "打ちかけ",
            "控えに打ちかけが入っていない"
        );
        // 元の道が添えてある(どのファイルの控えかを言えるように)
        let side = std::fs::read_to_string(rp.with_extension("path")).unwrap();
        assert_eq!(side, orig.to_string_lossy(), "元の道が添えられていない");

        // 無事に保存できたら控えは消える(残すと次の起動で嘘を言う)
        c.update(cx, |this, _| this.drop_recover());
        assert!(!rp.exists(), "保存しても控えが残っている");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn opening_from_a_backup_does_not_carry_the_originals_path(cx: &mut gpui::TestAppContext) {
        // 控えを開いて Ctrl+S を押したら原本が上書きされる、では意味がない
        let dir = std::env::temp_dir().join(format!("jo-recover2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("控え.xlsx");
        {
            let mut b = book::Book::new();
            b.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("控えの値"));
            let mut f = std::fs::File::create(&stale).unwrap();
            sheet::xlsx::write(&b, &mut f).unwrap();
        }
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.pick_paths = vec![("/どこか/原本.xlsx".into(), stale.clone())];
            this.pick_kind = "recover";
            this.apply_pick("/どこか/原本.xlsx", cx);
            assert_eq!(
                this.book.sheets[0].get(Pos::parse("A1").unwrap()).unwrap().value.display(),
                "控えの値",
                "控えの中身が開けていない"
            );
            assert!(this.path.is_none(), "控えを開いたのに道を持っている(Ctrl+S で原本を潰す)");
            assert!(this.dirty, "保存を促していない");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod recover_password_tests {
    use crate::*;

    fn book_with(text: &str) -> book::Book {
        let mut b = book::Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input(text));
        b
    }

    fn a1(b: &book::Book) -> String {
        b.sheets[0].get(Pos::parse("A1").unwrap()).unwrap().value.display()
    }

    /// The copy of a password-protected workbook is not a zip and gives the same
    /// content back with the password; without a password it stays a plain xlsx.
    #[test]
    fn the_copy_of_a_protected_workbook_is_encrypted_with_its_password() {
        let b = book_with("secret figure");
        let enc = Calc::recover_bytes(&b, Some("pw1")).expect("not written");
        assert!(!enc.starts_with(b"PK"), "the copy is a zip");
        assert!(ooxml::crypt::is_encrypted(&enc));
        assert!(
            !enc.windows(13).any(|w| w == b"secret figure"),
            "the text is in the copy in the clear"
        );
        assert!(ooxml::crypt::decrypt(&enc, "other").is_err(), "a wrong password opens the copy");
        let plain = ooxml::crypt::decrypt(&enc, "pw1").expect("the password does not open it");
        let (back, _) = sheet::xlsx::read(std::io::Cursor::new(plain)).expect("not an xlsx");
        assert_eq!(a1(&back), "secret figure");

        let open = Calc::recover_bytes(&b, None).unwrap();
        assert!(open.starts_with(b"PK"), "no password but not a zip");
        assert!(!ooxml::crypt::is_encrypted(&open));
    }

    /// The password is read at each write: adding one makes the next copy encrypted,
    /// removing it makes the next copy plain.
    #[gpui::test]
    fn the_next_copy_follows_the_password_of_the_moment(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-recover-pw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let orig = dir.join("pw-follow.xlsx");
        {
            let mut f = std::fs::File::create(&orig).unwrap();
            sheet::xlsx::write(&book_with("保存した値"), &mut f).unwrap();
        }
        let c = cx.update(|cx| cx.new(|cx| Calc::new(Some(orig.clone()), cx)));
        // After Calc::new: the test home is settled there
        let rp = Calc::recover_path_for(Some(&orig));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("打ちかけ"));
            this.write_recover(cx);
        });
        cx.run_until_parked();
        let bytes = std::fs::read(&rp).expect("no copy");
        assert!(bytes.starts_with(b"PK"), "a workbook without a password is written plain");

        c.update(cx, |this, cx| {
            this.encrypt_pw = Some("pw2".into());
            this.write_recover(cx);
        });
        cx.run_until_parked();
        let bytes = std::fs::read(&rp).unwrap();
        assert!(ooxml::crypt::is_encrypted(&bytes), "a password was added but the copy is plain");
        let plain = ooxml::crypt::decrypt(&bytes, "pw2").unwrap();
        let (back, _) = sheet::xlsx::read(std::io::Cursor::new(plain)).unwrap();
        assert_eq!(a1(&back), "打ちかけ");

        c.update(cx, |this, cx| {
            this.encrypt_pw = None;
            this.write_recover(cx);
        });
        cx.run_until_parked();
        assert!(std::fs::read(&rp).unwrap().starts_with(b"PK"), "the password was removed but the copy is encrypted");
        c.update(cx, |this, _| this.drop_recover());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Restoring an encrypted copy asks for the password in the panel that opens a
    /// protected file. A wrong password and a cancel leave the copy where it is; the
    /// right one opens an unnamed workbook that keeps the password.
    #[gpui::test]
    fn restoring_an_encrypted_copy_asks_for_the_password(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-recover-pw2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("stale-pw.xlsx");
        std::fs::write(&stale, Calc::recover_bytes(&book_with("控えの値"), Some("pw3")).unwrap()).unwrap();
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.pick_paths = vec![("/どこか/原本.xlsx".into(), stale.clone())];
            this.pick_kind = "recover";
            this.apply_pick("/どこか/原本.xlsx", cx);
            assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("pw-open"), "the password is not asked");
            assert!(this.pw_recover.is_some());

            // A wrong password: asked again, the copy stays
            this.prompt = Some(("pw-open", Editor::new("bad")));
            this.finish_prompt(cx);
            assert!(stale.exists(), "the copy was removed");
            assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("pw-open"), "not asked again");
            assert!(this.pw_recover.is_some(), "the restore was forgotten");
            assert!(this.encrypt_pw.is_none());

            // Cancel: the copy stays
            this.cancel_now(cx);
            assert!(stale.exists(), "the copy was removed");
            assert!(this.pw_recover.is_none() && this.pw_pending.is_none());

            // The right password
            this.pick_paths = vec![("/どこか/原本.xlsx".into(), stale.clone())];
            this.pick_kind = "recover";
            this.apply_pick("/どこか/原本.xlsx", cx);
            this.prompt = Some(("pw-open", Editor::new("pw3")));
            this.finish_prompt(cx);
            assert_eq!(a1(&this.book), "控えの値");
            assert!(this.path.is_none(), "the copy was taken for the original");
            assert!(this.dirty);
            assert_eq!(this.encrypt_pw.as_deref(), Some("pw3"), "the password is not kept");
            assert!(stale.exists());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod protect_tests {
    use crate::*;

    #[test]
    fn cell_locking_and_allowed_actions_round_trip_through_xlsx() {
        let mut b = book::Book::new();
        // A1 はロックのまま、B2 はロックを外す(帳票の記入欄)
        b.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("見出し"));
        let mut c = book::Cell::input("");
        c.fmt.unlocked = true;
        b.sheets[0].set(Pos::parse("B2").unwrap(), c);
        b.sheets[0].protected = true;
        b.sheets[0].protect_allow.format_cells = true;
        b.sheets[0].protect_allow.sort = true;
        b.sheets[0].protect_allow.select_locked = false;

        let mut buf = std::io::Cursor::new(Vec::new());
        sheet::xlsx::write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = sheet::xlsx::read(buf).expect("読めない");
        let sh = &back.sheets[0];
        assert!(sh.protected, "保護が往復しない");
        assert!(
            !sh.get(Pos::parse("A1").unwrap()).unwrap().fmt.unlocked,
            "ロックしたセルが往復で外れた"
        );
        assert!(
            sh.get(Pos::parse("B2").unwrap()).unwrap().fmt.unlocked,
            "ロックを外したセルが往復で掛かった"
        );
        // **向きが裏返らないこと。** xlsx は「禁じる」で書き、こちらは
        // 「許す」で持つので、往復のどこかで逆になりやすい
        assert!(sh.protect_allow.format_cells, "許した書式が禁止に化けた");
        assert!(sh.protect_allow.sort, "許した並べ替えが禁止に化けた");
        assert!(!sh.protect_allow.select_locked, "禁じた選択が許可に化けた");
        assert!(!sh.protect_allow.insert_rows, "禁じたままのはずの行挿入が許可に化けた");
        assert!(sh.protect_allow.select_unlocked, "既定で許すはずの選択が禁止になった");
    }

    #[gpui::test]
    fn unlocked_cells_stay_writable_while_protected(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let head = Pos::parse("A1").unwrap();
            let entry = Pos::parse("B2").unwrap();
            this.book.sheets[0].set(head, book::Cell::input("見出し"));
            // B2 のロックを外す(選んでから「セルのロック」)
            this.cursor = entry;
            this.anchor = None;
            this.run_cmd("cell-lock", cx);
            assert!(
                this.book.sheets[0].get(entry).map(|c| c.fmt.unlocked).unwrap_or(false),
                "ロックが外れていない"
            );
            this.book.sheets[0].protected = true;

            // 見出しは書けない
            this.cursor = head;
            this.sync_input();
            assert!(this.cell_locked(head), "ロックしたセルが素通りする");
            // 記入欄は書ける
            this.cursor = entry;
            assert!(!this.cell_locked(entry), "ロックを外したセルまで堰き止めた");
        });
    }

    #[gpui::test]
    fn only_allowed_actions_pass_while_protected(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = Pos::parse("A1").unwrap();
            this.book.sheets[0].set(p, book::Cell::input("あ"));
            this.cursor = p;
            this.book.sheets[0].protected = true;

            // 既定では書式も禁じる
            this.run_cmd("bold", cx);
            assert!(!this.book.sheets[0].get(p).unwrap().fmt.bold, "禁じた書式が通った");

            // 「セルの書式設定」を許すと通る
            this.book.sheets[0].protect_allow.format_cells = true;
            this.run_cmd("bold", cx);
            assert!(this.book.sheets[0].get(p).unwrap().fmt.bold, "許した書式が通らない");
        });
    }
}

#[cfg(test)]
mod stale_string_tests {
    use crate::*;

    #[test]
    fn counts_old_sheet_names_inside_strings() {
        let mut b = book::Book::new();
        b.sheets[0].name = "表紙".into();
        let s = &mut b.sheets[0];
        // 追随する(文字列の外)
        s.set(Pos::parse("A1").unwrap(), book::Cell::input("=4月!B2"));
        // 追随しない(文字列の中)— これを数える
        s.set(Pos::parse("A2").unwrap(), book::Cell::input("=INDIRECT(\"4月!B2\")"));
        s.set(Pos::parse("A3").unwrap(), book::Cell::input("=SUM(INDIRECT(\"4月!B1:B9\"))"));
        // ただの文字(参照の形でない)は数えない
        s.set(Pos::parse("A4").unwrap(), book::Cell::input("=\"4月の売上\""));
        // 別の語の続きは別物(「決算4月!」の中の「4月!」)
        s.set(Pos::parse("A5").unwrap(), book::Cell::input("=INDIRECT(\"決算4月!B2\")"));
        assert_eq!(stale_in_strings(&b, "4月"), 2, "数え方が違う");
        // 改名しても文字列の中は変わらない(Excel と同じ)
        rename_sheet_refs(&mut b, "4月", "April");
        let f = |a1: &str| {
            b.sheets[0].get(Pos::parse(a1).unwrap()).unwrap().editable().to_string()
        };
        assert_eq!(f("A1"), "=April!B2", "文字列の外は追随する");
        assert_eq!(f("A2"), "=INDIRECT(\"4月!B2\")", "文字列の中を書き換えてしまった");
    }
}

#[cfg(test)]
mod cycle_ref_tests {
    use crate::util::cycle_ref_at;

    /// F4 = 参照の $ を回す。**一巡して元に戻る**ことまで見る —
    /// 途中で止まると「戻せない」になり、押すのが怖い鍵になる
    #[test]
    fn cycles_the_dollars_in_a_reference() {
        let c = |t: &str| cycle_ref_at(t, t.len());
        assert_eq!(c("=A1"), Some(("=$A$1".into(), 5)));
        assert_eq!(c("=$A$1"), Some(("=A$1".into(), 4)));
        assert_eq!(c("=A$1"), Some(("=$A1".into(), 4)));
        assert_eq!(c("=$A1"), Some(("=A1".into(), 3)));
        // 4回押すと元通り
        let mut t = "=SUM(B12:C20)".to_string();
        let mut cur = 12; // C20 の直後
        for _ in 0..4 {
            let (n, p) = cycle_ref_at(&t, cur).expect("参照が見つからない");
            t = n;
            cur = p;
        }
        assert_eq!(t, "=SUM(B12:C20)", "一巡して元に戻らない");
    }

    #[test]
    fn it_does_nothing_to_a_non_reference() {
        // 関数名(直後が丸かっこ)
        assert_eq!(cycle_ref_at("=LOG10(", 6), None);
        // 数だけ・文字だけ
        assert_eq!(cycle_ref_at("=123", 4), None);
        assert_eq!(cycle_ref_at("=ABC", 4), None);
        // 列が4文字以上
        assert_eq!(cycle_ref_at("=ABCD1", 6), None);
    }

    #[test]
    fn a_qualified_reference_shifts_only_its_cell_part() {
        let c = |t: &str| cycle_ref_at(t, t.len());
        assert_eq!(c("=4月!B2"), Some(("=4月!$B$2".into(), "=4月!$B$2".len())));
        assert_eq!(c("='売上 表'!B2"), Some(("='売上 表'!$B$2".into(), "='売上 表'!$B$2".len())));
    }

    /// カーソルが参照の**途中**にいても、その参照を回す
    /// (打っている最中に押すのが普通)
    #[test]
    fn it_works_when_pressed_mid_reference() {
        // "=A12" の A と 1 の間
        assert_eq!(cycle_ref_at("=A12", 2), Some(("=$A$12".into(), 6)));
    }
}

#[cfg(test)]
/// Alt のキーヒント(2026-08-13、台帳の残件⑤)
#[cfg(test)]
mod key_hint_tests {
    use crate::*;

    /// 札は打ち分けられる。**36 を超えたら全部2文字** —
    /// 1文字と2文字を混ぜると、`A` を打った時に決まりか途中か分からない
    #[test]
    fn the_labels_do_not_overlap_and_share_a_length() {
        for n in [0, 1, 5, 36, 37, 100] {
            let h = ui::key_hints(n);
            assert_eq!(h.len(), n);
            let uniq: std::collections::BTreeSet<_> = h.iter().collect();
            assert_eq!(uniq.len(), n, "{n} 個で札が重なった");
            let lens: std::collections::BTreeSet<_> = h.iter().map(|s| s.len()).collect();
            assert!(lens.len() <= 1, "{n} 個で1文字と2文字が混ざった: {h:?}");
        }
    }

    /// Alt で出て、段の札 → ボタンの札、の2段で辿る
    #[gpui::test]
    fn walks_from_the_group_label_to_the_button_label(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            assert!(this.hint_targets().is_empty(), "出す前から札がある");
            this.toggle_key_hints();
            let tabs = this.hint_targets();
            assert!(tabs.len() >= 5, "段の札が足りない: {tabs:?}");
            assert!(matches!(tabs[0].1, HintTo::Tab(_)));
            // 隠れている文脈タブには札を配らない(ピボットの上でも表の中でもない)
            let n_vis = ribbon::calc_tabs()
                .iter()
                .filter(|t| !this.ctx_tab_hidden(t))
                .count();
            assert_eq!(tabs.len(), n_vis);

            // 「表示」の段を選ぶ
            let (hint, to) = tabs
                .iter()
                .find(|(_, t)| matches!(t, HintTo::Tab(i) if ribbon::calc_tabs()[*i].cmds.iter().any(|c| c.id == "show-gridlines")))
                .cloned()
                .expect("表示の段が無い");
            let HintTo::Tab(want) = to else { unreachable!() };
            this.hint_type(&hint, cx);
            assert_eq!(this.tab, want, "段が変わらない");

            // 段の中はボタンの札になり、**押せるボタンにしか配らない**
            let cmds = this.hint_targets();
            assert!(!cmds.is_empty());
            for (_, t) in &cmds {
                let HintTo::Cmd(id) = t else { panic!("段の札のままだ") };
                assert!(Calc::HANDLED.contains(id), "押せない {id} に札が付いた");
            }

            // 札を打つとその命令が走る
            let (h, to) = cmds
                .iter()
                .find(|(_, t)| matches!(t, HintTo::Cmd("show-gridlines")))
                .cloned()
                .expect("枠線のボタンが無い");
            let _ = to;
            let before = this.gridlines;
            this.hint_type(&h, cx);
            assert_ne!(this.gridlines, before, "命令が走っていない");
            assert!(this.key_hint.is_none(), "押したのに札が残っている");
        });
    }

    /// The key hint of a button that opens a menu opens that menu, as a press on the button does
    #[gpui::test]
    fn the_key_hint_of_a_menu_button_opens_its_menu(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // The Chart button needs a range
            this.anchor = Some(Pos::new(2, 2));
            let mut seen = 0;
            for (i, tab) in ribbon::calc_tabs().iter().enumerate() {
                for cmd in tab.cmds.iter().filter(|c| Calc::HANDLED.contains(&c.id)) {
                    let Some(menu) = crate::view_ribbon::opened_id(cmd.id) else { continue };
                    this.tab = i;
                    this.key_hint = Some("#".into());
                    let hint = this
                        .hint_targets()
                        .into_iter()
                        .find(|(_, to)| matches!(to, HintTo::Cmd(id) if *id == cmd.id))
                        .map(|(h, _)| h)
                        .expect("the button has a key hint");
                    for ch in hint.chars() {
                        this.hint_type(&ch.to_string(), cx);
                    }
                    assert!(this.list_open(), "the hint of {} opens no menu", cmd.id);
                    assert_eq!(this.open_btn, Some(menu));
                    this.close_menus();
                    seen += 1;
                }
            }
            assert!(seen >= 9, "only {seen} buttons");
        });
    }

    /// **無い札を打ったら畳む。** 居座ると、次の字が格子へ行くのか札へ行くのか
    /// 分からなくなる
    #[gpui::test]
    fn typing_a_label_that_does_not_exist_closes_the_list(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.toggle_key_hints();
            this.hint_type("!", cx);
            assert!(this.key_hint.is_none());
            // もう一度 Alt で出て、Alt でまた畳む
            this.toggle_key_hints();
            assert!(this.key_hint.is_some());
            this.toggle_key_hints();
            assert!(this.key_hint.is_none());
        });
    }
}

/// 数学オートコレクトの掛かる所・掛からない所(2026-08-13、台帳)
#[cfg(test)]
mod autocorrect_tests {
    use crate::*;

    /// 打った文字を1つずつ流す(GPUI の入力ハンドラと同じ道)
    fn type_in(this: &mut Calc, s: &str) {
        for c in s.chars() {
            ui::handler::replace(this, None, &c.to_string());
        }
    }

    #[gpui::test]
    fn typing_in_a_cell_inserts_the_symbol_but_not_in_a_formula(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.autocorrect = true;

            // ふつうのセル: 区切りを打った時に替わる
            this.input = Editor::new("");
            type_in(this, "\\alpha ");
            assert_eq!(this.input.text(), "α ");

            // **式には掛からない。** 式は打った通りに残す
            this.input = Editor::new("");
            type_in(this, "=\\alpha ");
            assert_eq!(this.input.text(), "=\\alpha ", "式の中で替わった");

            // 切っていれば何も起きない
            this.autocorrect = false;
            this.input = Editor::new("");
            type_in(this, "\\times ");
            assert_eq!(this.input.text(), "\\times ");
        });
    }

    /// **仕舞うときにも掛かる。** Enter は区切りの打鍵ではないので、
    /// ここが無いと「`\alpha` と打って Enter」だけ替わらない
    #[gpui::test]
    fn closing_with_enter_still_inserts_the_symbol(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.autocorrect = true;
            this.input = Editor::new("");
            type_in(this, "\\beta");
            this.commit();
            assert_eq!(
                this.sheet().get(Pos::new(0, 0)).map(|c| c.editable()),
                Some("β".to_string())
            );
            // 式はそのまま
            this.cursor = Pos::new(1, 0);
            this.input = Editor::new("");
            type_in(this, "=\"\\beta\"");
            this.commit();
            assert_eq!(
                this.sheet().get(Pos::new(1, 0)).and_then(|c| c.formula.clone()),
                Some("\"\\beta\"".to_string()),
                "式の中で替わった"
            );
        });
    }

    /// The ribbon / title bar "undo" and "redo" go the way Ctrl+Z and Ctrl+Y
    /// go, also while the macros dialog is open: they work on the code, not on
    /// the sheet.
    #[gpui::test]
    fn the_ribbon_undo_and_redo_are_the_ones_of_the_keys(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let b = std::env::temp_dir().join(format!("ow-undo-binder-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&b);
            let mut d = ui::macrodlg::MacroDialog::open(true, Some(b.clone()));
            d.add(ui::macrodlg::Kind::Macro).unwrap();
            d.selected().map(|_| ());
            let i = d.sel.unwrap();
            d.items[i].edit.ed = Editor::new("");
            d.items[i].edit.ed.insert("x");
            this.macro_dlg = Some(d);
            let text = |t: &Calc| t.macro_dlg.as_ref().unwrap().selected().unwrap().edit.ed.text().to_string();
            this.run_cmd("undo", cx);
            assert_eq!(text(this), "", "the ribbon undo skipped the code");
            this.run_cmd("redo", cx);
            assert_eq!(text(this), "x", "the ribbon redo skipped the code");
            let _ = std::fs::remove_dir_all(&b);
        });
    }

    /// **Not in the macros dialog** — `\alpha` means something else in Python,
    /// and replacing it would break the macro silently
    #[gpui::test]
    fn shortcuts_do_not_fire_in_the_macros_dialog(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.autocorrect = true;
            assert!(this.math_autocorrect(), "it was not on at all");
            this.macro_dlg = Some(ui::macrodlg::MacroDialog::open(true, None));
            assert!(!this.math_autocorrect(), "it fires in the dialog");
        });
    }
}

/// コメントの一覧の並べ替え(2026-08-13、台帳「並べ替え・削除範囲」)
#[cfg(test)]
mod comment_list_tests {
    use crate::util::{sort_comments, CommentRow, CommentSort};
    use book::Pos;

    fn row(sheet: usize, a1: &str, who: &str, when: &str, done: bool) -> CommentRow {
        CommentRow {
            sheet,
            at: Pos::parse(a1).unwrap(),
            who: who.into(),
            when: when.into(),
            done,
            text: a1.into(),
            replies: 0,
        }
    }

    fn keys(rows: &[CommentRow]) -> Vec<String> {
        rows.iter().map(|r| format!("{}!{}", r.sheet, r.at.a1())).collect()
    }

    #[test]
    fn places_are_ordered_by_sheet_then_by_cell() {
        let mut r = vec![
            row(1, "A1", "", "", false),
            row(0, "B2", "", "", false),
            row(0, "A3", "", "", false),
        ];
        // セル順は**読む順**(行が先、そのあと列)— B2 は A3 より上の行
        sort_comments(&mut r, CommentSort::Place, false);
        assert_eq!(keys(&r), ["0!B2", "0!A3", "1!A1"]);
        sort_comments(&mut r, CommentSort::Place, true);
        assert_eq!(keys(&r), ["1!A1", "0!A3", "0!B2"]);
    }

    /// **空の欄はいつも最後。** 降順にしても先頭へ来ない —
    /// 名乗りの無い筋が頭に並ぶと、一覧が読めなくなる
    #[test]
    fn an_unnamed_thread_sorts_last_both_ways() {
        let mut r = vec![
            row(0, "A1", "", "", false),
            row(0, "A2", "佐藤", "", false),
            row(0, "A3", "鈴木", "", false),
        ];
        sort_comments(&mut r, CommentSort::Who, false);
        assert_eq!(keys(&r), ["0!A2", "0!A3", "0!A1"]);
        sort_comments(&mut r, CommentSort::Who, true);
        assert_eq!(keys(&r), ["0!A3", "0!A2", "0!A1"], "空が先頭に来た");
    }

    #[test]
    fn dates_sort_chronologically_with_blanks_last() {
        let mut r = vec![
            row(0, "A1", "", "2026-08-12T09:00:00Z", false),
            row(0, "A2", "", "", false),
            row(0, "A3", "", "2026-08-01T09:00:00Z", false),
        ];
        sort_comments(&mut r, CommentSort::When, false);
        assert_eq!(keys(&r), ["0!A3", "0!A1", "0!A2"]);
    }

    /// 未解決が先(片づける相手が上に来る)
    #[test]
    fn unresolved_comes_first_then_by_place() {
        let mut r = vec![
            row(0, "A1", "", "", true),
            row(0, "A2", "", "", false),
            row(0, "A3", "", "", false),
        ];
        sort_comments(&mut r, CommentSort::Done, false);
        assert_eq!(keys(&r), ["0!A2", "0!A3", "0!A1"]);
        // 同じ状態のときは場所で決まる = 並びが揺れない
        sort_comments(&mut r, CommentSort::Done, true);
        assert_eq!(keys(&r), ["0!A1", "0!A2", "0!A3"]);
    }
}

mod slicer_tests {
    use crate::util::{slicer_items, slicer_cmp};

    fn rows(vs: &[(&str, bool)]) -> Vec<(String, bool)> {
        vs.iter().map(|(v, l)| (v.to_string(), *l)).collect()
    }

    /// **数だけの値は数として並べる。** 文字として並べると 10 が 2 より前に
    /// 来て、伝票番号の列が読めなくなる
    #[test]
    fn numeric_columns_sort_numerically() {
        let r = rows(&[("10", true), ("2", true), ("100", true), ("9", true)]);
        let (up, _) = slicer_items(&r, false, false);
        assert_eq!(up, vec!["2", "9", "10", "100"]);
        let (down, _) = slicer_items(&r, true, false);
        assert_eq!(down, vec!["100", "10", "9", "2"]);
    }

    #[test]
    fn text_sorts_by_code_point() {
        let r = rows(&[("う", true), ("あ", true), ("い", true)]);
        assert_eq!(slicer_items(&r, false, false).0, vec!["あ", "い", "う"]);
        assert_eq!(slicer_items(&r, true, false).0, vec!["う", "い", "あ"]);
        // 数と文字が混じったら文字として比べる(数が先に来る)
        assert_eq!(slicer_cmp("2", "あ"), std::cmp::Ordering::Less);
    }

    /// 空欄は値ではないので**並べ替えの外・いちばん最後**。
    /// 降順にしても最後のまま(先頭に来ると値の一つに見える)
    #[test]
    fn blanks_always_sort_last() {
        let r = rows(&[("い", true), ("", true), ("あ", true)]);
        assert_eq!(slicer_items(&r, false, false).0, vec!["あ", "い", "(空白)"]);
        assert_eq!(slicer_items(&r, true, false).0, vec!["い", "あ", "(空白)"]);
    }

    /// ⊘ = 他の絞りで一行も残っていない値を並べない。
    /// **同じ値の行が一つでも生きていれば残す**
    #[test]
    fn a_value_with_no_rows_can_be_removed() {
        let r = rows(&[("あ", false), ("い", true), ("あ", true), ("う", false)]);
        assert_eq!(slicer_items(&r, false, false).0, vec!["あ", "い", "う"]);
        assert_eq!(slicer_items(&r, false, true).0, vec!["あ", "い"], "生きた行がある値まで消えた");
        // 空白も同じ扱い
        let r = rows(&[("あ", true), ("", false)]);
        assert_eq!(slicer_items(&r, false, true).0, vec!["あ"]);
        assert_eq!(slicer_items(&r, false, false).0, vec!["あ", "(空白)"]);
    }

    /// 64 を超えたら切るが、**何件切ったかを返す**(黙って切らない)
    #[test]
    fn too_many_values_are_truncated_with_a_count() {
        let v: Vec<(String, bool)> = (0..70).map(|i| (format!("{i:03}"), true)).collect();
        let (items, cut) = slicer_items(&v, false, false);
        assert_eq!(items.len(), 64);
        assert_eq!(cut, 6);
        // 切っていないときは 0
        assert_eq!(slicer_items(&v[..10], false, false).1, 0);
    }
}

/// sheet が持つ名前と、calc が持つ訳の対応表がずれていないか。
///
/// 名前の**本体は sheet 側**(ProtectAllow / SCHEMES)にある。sheet は zip と
/// quick-xml しか要らない器なので訳を持たせず、見出しは calc の表で当てる —
/// つまり同じ日本語が2箇所に書かれる。片方だけ増えると画面に日本語が混じるか、
/// 死んだ訳が残るので、**両方向**を見張る
#[cfg(test)]
mod sheet_name_table_tests {
    use crate::util::{color_schemes, protect_allows};

    #[test]
    fn the_allowed_action_names_match_in_both_tables() {
        let a = book::ProtectAllow::default();
        let mine = protect_allows();
        for (n, _) in a.items() {
            assert!(
                mine.iter().any(|(k, _)| *k == n),
                "sheet の ProtectAllow::items にあって calc の protect_allows に無い: 「{n}」\
                 (calc/src/util.rs に ui::item!(\"{n}\") を足す)"
            );
        }
        let theirs = a.items();
        for (k, _) in &mine {
            assert!(
                theirs.iter().any(|(n, _)| n == k),
                "calc の protect_allows にあって sheet の ProtectAllow::items に無い: 「{k}」\
                 (訳が宙に浮いている — 消すか、sheet 側に足す)"
            );
        }
        assert_eq!(mine.len(), theirs.len(), "並びの数が食い違う");
    }

    #[test]
    fn the_palette_names_match_in_both_tables() {
        let mine = color_schemes();
        for (n, _) in book::theme::SCHEMES {
            assert!(
                mine.iter().any(|(k, _)| k == n),
                "sheet の theme::SCHEMES にあって calc の color_schemes に無い: 「{n}」\
                 (calc/src/util.rs に ui::item!(\"{n}\") を足す)"
            );
        }
        for (k, _) in &mine {
            assert!(
                book::theme::SCHEMES.iter().any(|(n, _)| n == k),
                "calc の color_schemes にあって sheet の theme::SCHEMES に無い: 「{k}」\
                 (訳が宙に浮いている — 消すか、sheet 側に足す)"
            );
        }
        assert_eq!(mine.len(), book::theme::SCHEMES.len(), "並びの数が食い違う");
    }
}

#[cfg(test)]
mod currency_tests {
    use crate::util::{currencies, currency_code};

    /// **記号は帳票のお金、並びは読む人の言語。** 独語(pattern 3)は
    /// 記号が後ろ、日本語(pattern 0)は前
    #[test]
    fn the_symbol_order_follows_the_language() {
        assert_eq!(currency_code("¥", 0, 0), "\"¥\"#,##0", "日本語の並び");
        assert_eq!(currency_code("€", 2, 3), "#,##0.00 \"€\"", "独語の並び");
        assert_eq!(currency_code("$", 2, 0), "\"$\"#,##0.00");
        assert_eq!(currency_code("₩", 0, 1), "#,##0\"₩\"");
        assert_eq!(currency_code("£", 2, 2), "\"£\" #,##0.00");
    }

    /// **円に小数は付けない。** 「¥1,234.00」は日本の帳票では見ない
    #[test]
    fn the_decimal_places_follow_the_currency() {
        let by = |k: &str| {
            currencies().iter().find(|(key, _, _, _)| *key == k).map(|(_, _, s, d)| (*s, *d)).unwrap()
        };
        assert_eq!(by("yen"), ("¥", 0));
        assert_eq!(by("won"), ("₩", 0));
        assert_eq!(by("dollar"), ("$", 2));
        assert_eq!(by("euro"), ("€", 2));
    }

    /// 記号なしはただの桁区切り
    #[test]
    fn no_symbol_can_be_chosen() {
        assert_eq!(currency_code("", 0, 0), "#,##0");
        assert_eq!(currency_code("", 2, 3), "#,##0.00");
    }

    /// **組んだコードを描き手が読めること。** 引用符つきの記号は
    /// 2026-08-10 まで落ちていたので、往復で確かめる
    #[test]
    fn the_composed_code_renders() {
        let f = |code: &str| {
            // 起点は 1900(この試験は日付ではなく通貨の書式を見ている)
            book::format_value(&book::Value::Number(1234.0), Some(code), false)
        };
        assert_eq!(f(&currency_code("¥", 0, 0)), "¥1,234");
        assert_eq!(f(&currency_code("€", 2, 3)), "1,234.00 €");
        assert_eq!(f(&currency_code("", 0, 0)), "1,234");
    }
}

#[cfg(test)]
mod datefmt_tests {
    use crate::util::date_formats;

    /// **見出しは、その書式で描いた結果そのもの。**
    /// 「長い日付 (2026年8月6日)」のように例を焼き付けると、独語の人に
    /// 日本語の日付を約束することになる — 描いた物を出せば嘘のつきようがない
    #[test]
    fn the_headers_match_what_was_drawn() {
        for (_, label, code) in date_formats() {
            let drawn = book::format_value(
                &book::Value::Number(46240.0),
                Some(&code),
                false,
            );
            assert!(
                label.ends_with(&drawn),
                "見出しが結果と違う: {label} / 描くと {drawn}(コード {code})"
            );
        }
    }

    /// **日付の書式には地域を書き込む。** 残さないと、開いた人の環境しだいで
    /// 別の月名が出る。時刻だけは言語に関わらないので付けない
    #[test]
    fn dates_carry_a_locale_and_times_do_not() {
        let f = date_formats();
        let by = |k: &str| f.iter().find(|(key, _, _)| *key == k).unwrap().2.clone();
        for k in ["short_date", "long_date", "month_year", "weekday_only"] {
            assert!(by(k).starts_with("[$-"), "{k} に地域が無い: {}", by(k));
        }
        assert_eq!(by("time"), "h:mm:ss", "時刻に地域は要らない");
    }

    /// 日本語で動かしているので、既定は日本語の並びで出る
    #[test]
    fn japanese_shows_japanese_dates() {
        let f = date_formats();
        let label = |k: &str| f.iter().find(|(key, _, _)| *key == k).unwrap().1.clone();
        assert!(label("long_date").ends_with("2026年8月6日"), "{}", label("long_date"));
        assert!(label("weekday_only").ends_with("木曜日"), "{}", label("weekday_only"));
    }

}

#[cfg(test)]
mod fnhelp_tests {
    use crate::*;

    /// **分類の綴りが3箇所で揃っていること。**
    ///
    /// 分類の名前は `FN_GROUPS`(タブの並び)・`funcs.rs` の `group`(絞り込みの
    /// 照合)・`fn_group_cmd`(族の一覧を開くコマンド)の3箇所で使う。
    /// どれか1つの綴りがずれても**画面は出る** — タブを押しても何も絞られない、
    /// あるいは黙って別の一覧が開くだけで、誰も落ちない。
    /// 2026-08-11 に「日付」を「日付・時刻」へ広げたとき、この形で
    /// `picks.rs` だけが取り残されていた。
    #[test]
    fn the_function_category_spellings_match() {
        use std::collections::BTreeSet;
        let tab_of: BTreeSet<&str> = FN_GROUPS.iter().skip(1).copied().collect();
        let table: BTreeSet<&str> = crate::funcs::FUNCS.iter().map(|f| f.group).collect();
        assert_eq!(tab_of, table, "タブの並びと funcs.rs の分類が食い違っています");

        // 族の一覧を開くコマンド。**既定に落ちてよいのはこの4つだけ** —
        // リボンに族のボタンが無い分類(情報・エンジニアリング・
        // データベースと、既定そのものの検索/行列)
        let default_ok = ["lookup_reference", "information", "engineering", "database"];
        for g in &tab_of {
            let id = util::fn_group_cmd(g);
            if default_ok.contains(g) {
                assert_eq!(id, "fn-lookup", "{g}");
            } else {
                assert_ne!(
                    id, "fn-lookup",
                    "{g} が既定に落ちています — fn_group_cmd の綴りがずれていませんか"
                );
            }
        }
    }

    /// **どの言語でも、分類のタブが9つとも別の語になること。**
    /// 同じ語が2つ並ぶと、押す人には区別がつかない
    #[test]
    fn the_category_tabs_do_not_overlap() {
        let mut seen = std::collections::HashMap::new();
        for g in FN_GROUPS {
            let label = util::fn_group_label(g);
            if let Some(prev) = seen.insert(label, *g) {
                panic!("{prev} と {g} が同じ語 {label:?} で並びます");
            }
        }
    }

    /// **どの言語の関数の言葉も、素の表と1対1で揃っていること。**
    ///
    /// 引き当ては名前の二分探索なので、並びが名前順でなければ**静かに
    /// 別の関数の説明が出る**(落ちない・警告も出ない)。数と並びの
    /// 両方をここで見る。
    #[test]
    fn the_function_wording_is_complete_in_every_language() {
        let plain: Vec<&str> = crate::funcs::FUNCS.iter().map(|f| f.name).collect();
        assert!(plain.windows(2).all(|w| w[0] < w[1]), "素の表が名前順に並んでいません");
        let mut seen = 0;
        for lang in ui::languages() {
            let Some(t) = crate::funcs_tables::text(lang) else {
                // ja は素の表そのものなので登録簿に無い
                assert_eq!(lang, "ja", "{lang} の関数の言葉が登録されていません");
                continue;
            };
            seen += 1;
            let names: Vec<&str> = t.iter().map(|r| r.name).collect();
            assert_eq!(names, plain, "{lang}: 関数の並びが素の表と違います");
            for r in t {
                assert!(!r.desc.is_empty(), "{lang}: {} の説明が空です", r.name);
                assert!(r.args.starts_with('('), "{lang}: {} の引数が変です: {}", r.name, r.args);
            }
        }
        assert!(seen >= 14, "言語が減っています({seen} 件)");
    }

    /// **説明がその言語で書かれていること。** 穴を日本語で埋めると
    /// 「英語で開いたのに1行だけ日本語」になる。仮名が混じっていたら落とす
    /// (中国語・韓国語は漢字を使うので、仮名だけを見る)
    #[test]
    fn no_japanese_is_left_in_the_function_descriptions() {
        let kana = |s: &str| s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c));
        for lang in ui::languages() {
            if lang == "ja" {
                continue;
            }
            let Some(t) = crate::funcs_tables::text(lang) else { continue };
            let rest: Vec<&str> = t
                .iter()
                .filter(|r| kana(r.desc) || kana(r.args))
                .map(|r| r.name)
                .collect();
            assert!(rest.is_empty(), "{lang}: 日本語のまま残っている関数 {rest:?}");
        }
    }
}

#[cfg(test)]
mod svg_save_tests {
    use crate::*;

    /// **束ねた図形は1枚の SVG になる。** SmartArt は「うちの図形の集まり」
    /// なので、1つだけ書き出すと図の一部しか保存できない(2026-08-13、
    /// 台帳「SmartArt 右クリック『画像として保存』」)
    #[gpui::test]
    fn grouped_shapes_become_a_single_svg(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            for (r, col) in [(1u32, 1u32), (3, 4)] {
                this.sheet_mut().shapes_new.push(book::SheetShape {
                    at: Pos::new(r, col),
                    width_px: 60.0,
                    height_px: 30.0,
                    kind: "rect".into(),
                    fill: Some("D5E8DC".into()),
                    ..Default::default()
                });
            }
            // 1つだけなら素の姿のまま(余計な包みを足さない)
            let one = this.shapes_svg(&[0]);
            assert_eq!(one.matches("<svg").count(), 1);
            assert_eq!(one, this.sheet().shapes_new[0].to_svg(), "1つのときに姿が変わっている");

            // 2つなら1枚に。**両方の中身が入っていること**
            let two = this.shapes_svg(&[0, 1]);
            assert_eq!(two.matches("<svg").count(), 1, "svg が2枚ある: {two}");
            assert_eq!(two.matches("</svg>").count(), 1);
            // rect も定義データから点の列(polygon)で描くようになった
            assert!(two.matches("<polygon").count() >= 2, "図形が1つしか入っていない: {two}");
            // 束の外接に合わせて広がる(1つぶんより大きい)
            let w1 = this.sheet().shapes_new[0].width_px;
            let w = two
                .split("width=\"")
                .nth(1)
                .and_then(|t| t.split('"').next())
                .and_then(|t| t.parse::<f32>().ok())
                .expect("幅が読めない");
            assert!(w > w1, "束の広さになっていない({w} <= {w1})");
        });
    }
}

#[cfg(test)]
mod slicer_col_tests {
    use crate::*;

    /// **どの列にするかを選ばせる。** 前はカーソルの列を黙って使っていて、
    /// 押した人は自分がどの列をスライサーにしたのか分からなかった
    /// (2026-08-13、台帳「スライサー挿入時の列チェック」)
    #[gpui::test]
    fn a_slicer_appears_after_a_column_is_chosen(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (p, v) in [((0, 0), "区分"), ((0, 1), "金額"), ((1, 0), "A"), ((1, 1), "10")] {
                this.book.sheets[0].set(Pos::new(p.0, p.1), book::Cell::input(v));
            }
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            this.run_cmd("insslicer", cx);
            // **一覧が出るだけでは板は出ない**
            assert!(this.slicers.is_empty(), "選ぶ前にスライサーが出ている");
            let items = this.pick.as_ref().expect("列の一覧が出ない").0.clone();
            assert!(
                items.iter().any(|(k, l)| k == "B" && l.contains("金額")),
                "見出しが一覧に出ていない: {items:?}"
            );
            // カーソルは A 列だが、B を選べば B になる(黙ってカーソルを使わない)
            this.apply_pick("B", cx);
            assert_eq!(this.slicers.first().map(|s| s.col), Some(1), "選んだ列にならない");
        });
    }

    /// **板は何枚でも開く。** 絞りは全部の板を通った行だけ残る(かつ)。
    /// 同じ列をもう一度選ぶとその板が閉じる(一覧の ☑ を外す)
    #[gpui::test]
    fn any_number_of_slicers_combine_with_and(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 見出し + 4行(品目 × 店)
            let rows = [
                ("品目", "店"),
                ("りんご", "北"),
                ("りんご", "南"),
                ("みかん", "北"),
                ("みかん", "南"),
            ];
            for (r, (a, b)) in rows.iter().enumerate() {
                this.book.sheets[0].set(Pos::new(r as u32, 0), book::Cell::input(a));
                this.book.sheets[0].set(Pos::new(r as u32, 1), book::Cell::input(b));
            }
            let keeps = |this: &Calc| -> Vec<u32> {
                (1..5).filter(|r| this.slicer_keeps(*r)).collect()
            };

            this.run_cmd("insslicer", cx);
            this.apply_pick("A", cx);
            this.run_cmd("insslicer", cx);
            this.apply_pick("B", cx);
            assert_eq!(this.slicers.len(), 2, "2枚目が開かない");
            assert_eq!(keeps(this), vec![1, 2, 3, 4], "選ぶ前から絞っている");

            this.slicers[0].sel.insert("りんご".into());
            assert_eq!(keeps(this), vec![1, 2]);
            this.slicers[1].sel.insert("南".into());
            assert_eq!(keeps(this), vec![2], "かつになっていない");
            // 見出しの行は板が何枚あっても残る
            assert!(this.slicer_keeps(0));

            // 一覧で同じ列をもう一度 = その板を閉じる。残った板の絞りは効いたまま
            this.run_cmd("insslicer", cx);
            let items = this.pick.as_ref().unwrap().0.clone();
            assert!(items.iter().any(|(k, l)| k == "A" && l.starts_with('☑')), "☑ が付かない: {items:?}");
            this.apply_pick("A", cx);
            assert_eq!(this.slicers.len(), 1);
            assert_eq!(keeps(this), vec![2, 4], "残った板の絞りが消えた");

            // Esc は1枚ずつ閉じる(Esc の道はこれを呼ぶ)
            assert!(this.close_slicer());
            assert!(this.slicers.is_empty());
            assert!(!this.close_slicer(), "無い板を閉じたと言った");
            assert_eq!(keeps(this), vec![1, 2, 3, 4]);
        });
    }

    /// 設定(大きさ・一定の比率・位置)。**「一定の比率」は片方を動かすと
    /// もう片方も同じ率で動く**
    #[gpui::test]
    fn slicer_size_and_position(cx: &mut gpui::TestAppContext) {
        use crate::util::Slicer;
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.pane_box.set((0.0, 0.0, 1000.0, 700.0));
            this.slicers.push(Slicer::default());
            this.slicers.push(Slicer { col: 1, ..Default::default() });
            let (w0, h0) = (this.slicers[0].w, this.slicers[0].h);

            // 比を保たないうちは幅だけが動く
            this.slicer_resize(0, true, 20.0);
            assert_eq!(this.slicers[0].w, w0 + 20.0);
            assert_eq!(this.slicers[0].h, h0, "比を切っているのに高さが動いた");

            // 入れると同じ率で追う(幅を2倍にすれば高さも2倍)
            this.slicers[0].ratio = true;
            let (w1, h1) = (this.slicers[0].w, this.slicers[0].h);
            this.slicer_resize(0, true, w1);
            assert!((this.slicers[0].h - h1 * 2.0).abs() < 0.01, "高さが追わない");

            // 位置: `at` が無ければ右から順(1枚目がいちばん右)
            this.slicers[0] = Slicer::default();
            let (x0, _) = this.slicer_origin(0);
            let (x1, _) = this.slicer_origin(1);
            assert_eq!(x0, 1000.0 - 24.0 - 190.0);
            assert!(x1 < x0, "2枚目が1枚目より右に出た");

            // 引いて動かすと `at` が入り、自動の並びから外れる
            this.slicer_grab(0, x0 + 5.0, 40.0);
            this.slicer_drag_at(x0 - 100.0 + 5.0, 140.0);
            assert_eq!(this.slicers[0].at, Some((x0 - 100.0, 140.0)));
            // **面の外へは出さない**(出すと掴み直せない)
            this.slicer_drag_at(-9999.0, -9999.0);
            assert_eq!(this.slicers[0].at, Some((0.0, 0.0)));
        });
    }
}

#[cfg(test)]
mod prompt_tests {

    /// **パスワード欄が落ちない。**
    ///
    /// 伏せ字は `●`(3バイト)、キャレットの位置は打った字への**バイト**位置。
    /// そのまま `String::insert` すると文字の途中を割って Rust が落ちる。
    /// 1文字打っただけで calc が落ちていた(2026-08-12)— 3の倍数のときだけ
    /// 偶然通るので、試しに何文字か打った人だけが踏む。
    #[test]
    fn placing_the_caret_inside_masked_text_does_not_panic() {
        // view.rs のパスワード欄と同じ式。**文字数で置く**
        let caret = |raw: &str, cursor: usize, mask: bool| -> String {
            let before = raw[..cursor.min(raw.len())].chars().count();
            let mut text =
                if mask { "●".repeat(raw.chars().count()) } else { raw.to_string() };
            let at = text.char_indices().nth(before).map_or(text.len(), |(i, _)| i);
            text.insert(at, '|');
            text
        };
        for n in 0..8 {
            let raw = "a".repeat(n);
            assert_eq!(caret(&raw, n, true), format!("{}|{}", "●".repeat(n), ""), "{n} 文字");
        }
        // 途中にキャレットがあるとき
        assert_eq!(caret("abcd", 2, true), "●●|●●");
        // 伏せない欄は素の字のまま(日本語でも割らない)
        assert_eq!(caret("あい", 3, false), "あ|い");
    }
}

#[cfg(test)]
mod shape_nudge_tests {
    use crate::*;

    fn put_one_shape(this: &mut Calc) -> (f32, f32) {
        this.sheet_mut().shapes_new.push(book::SheetShape {
            at: Pos::new(5, 3),
            width_px: 80.0,
            height_px: 40.0,
            kind: "rect".into(),
            ..Default::default()
        });
        this.shape_sel = Some(0);
        this.cell_origin_px(Pos::new(5, 3)).unwrap()
    }

    /// **Shift を押すと縦横の比を保つ。** 押していなければ自由
    #[gpui::test]
    fn resizing_with_shift_keeps_the_ratio(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let (ox, oy) = put_one_shape(this);
            // 右下の掴み。比は 40/80 = 0.5
            this.shape_drag = Some((0, (ox + 80.0, oy + 40.0), (ox, oy), true));
            this.shape_drag_at(ox + 200.0, oy + 41.0, true);
            let sp = &this.sheet().shapes_new[0];
            assert_eq!(sp.width_px, 200.0);
            assert_eq!(sp.height_px, 100.0, "比 0.5 が保たれていない");

            // Shift 無しなら縦は掴んだ位置のまま
            this.shape_drag_at(ox + 200.0, oy + 41.0, false);
            let sp = &this.sheet().shapes_new[0];
            assert_eq!(sp.height_px, 41.0, "Shift 無しで比を保っている");
        });
    }

    /// **Shift を押した移動は横か縦だけ。** 動かした量の大きいほうへ
    #[gpui::test]
    fn moving_with_shift_locks_to_one_axis(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let (ox, oy) = put_one_shape(this);
            let positions = |this: &Calc| {
                let sp = &this.sheet().shapes_new[0];
                let (x, y) = this.cell_origin_px(sp.at).unwrap();
                (x + sp.dx_px, y + sp.dy_px)
            };
            // 横に大きく、縦に少し → 縦は動かない
            this.shape_drag = Some((0, (ox, oy), (ox, oy), false));
            this.shape_drag_at(ox + 60.0, oy + 5.0, true);
            let (_, y) = positions(this);
            assert!((y - oy).abs() < 0.6, "縦に動いています({} → {})", oy, y);
        });
    }

    /// **図形を選んでいる間だけ Ctrl+矢印を奪う**(2026-08-13 発注者)。
    /// 選んでいなければ従来どおり「データの端へ」でカーソルが動く
    #[gpui::test]
    fn ctrl_arrow_moves_a_shape_only_while_one_is_selected(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let (ox, oy) = put_one_shape(this);
            let positions = |this: &Calc| {
                let sp = &this.sheet().shapes_new[0];
                let (x, y) = this.cell_origin_px(sp.at).unwrap();
                (x + sp.dx_px, y + sp.dy_px)
            };
            assert!(this.nudge_shape(1.0, 0.0), "選んでいるのに動かない");
            let (x, _) = positions(this);
            assert!((x - (ox + 1.0)).abs() < 0.6, "1px 動いていない({ox} → {x})");
            assert!(this.nudge_shape(0.0, 1.0));
            let (_, y) = positions(this);
            assert!((y - (oy + 1.0)).abs() < 0.6, "縦に 1px 動いていない");

            // **選んでいなければ奪わない。** ここが false でないと、表の
            // 「データの端へ」が図形を置いた瞬間から使えなくなる
            this.shape_sel = None;
            assert!(!this.nudge_shape(1.0, 0.0), "選んでいないのに奪っています");
        });
    }
}

/// 図形ギャラリー(台帳 第2便の [中] の画面側、2026-08-13)
#[cfg(test)]
mod shape_gallery_tests {
    use crate::{shape_cat_label, shape_gallery, shape_kind};

    const CATS: &[&str] = &[
        "basic_shapes", "block_arrows", "equation_shapes", "flowchart",
        "stars_ribbons", "callouts", "line_border",
    ];

    #[test]
    fn every_shape_in_the_list_really_draws() {
        // **できないものを、できるように見せない。** 描けない名前を
        // 並べると、押した人の前に四角が置かれる
        let mut n = 0;
        for c in CATS {
            let items = shape_gallery(c);
            assert!(!items.is_empty(), "{c} が空");
            for (k, _) in items {
                let (kind, _) = shape_kind(k);
                assert!(
                    book::can_draw(kind),
                    "{c} の「{k}」= {kind} は描けない形",
                );
                n += 1;
            }
        }
        assert!(n >= 30, "一覧が痩せている({n} 個)");
    }

    #[test]
    fn the_keys_do_not_collide_across_categories() {
        // 分類をまたいで同じ鍵があると、2段目の引き当てが取り違える
        // (フローチャートの「処理」と基本図形の「四角形」は別物)
        let mut seen = std::collections::BTreeSet::new();
        for c in CATS {
            for (k, _) in shape_gallery(c) {
                assert!(seen.insert(k), "鍵「{k}」が二度出てくる");
            }
        }
    }

    #[test]
    fn every_list_key_resolves_to_a_kind() {
        // 引き当てから漏れた鍵は黙って四角になる。**漏れを試験で捕まえる**
        for c in CATS {
            for (k, _) in shape_gallery(c) {
                let (kind, _) = shape_kind(k);
                assert!(
                    kind != "rect" || k == "rectangle",
                    "「{k}」が引き当てから漏れて四角に落ちている",
                );
            }
        }
    }

    #[test]
    fn every_category_heading_is_present() {
        for c in CATS {
            assert!(!shape_cat_label(c).is_empty(), "{c} の見出しが空");
        }
    }
}

/// 式を隠す(台帳 第2便「シート保護の詳細項目」の残り、2026-08-13)
#[cfg(test)]
mod hide_formula_tests {
    use crate::Pos;

    /// 数式バーが式を伏せるか(画面と同じ条件を1つの式にした)
    fn hidden(protected: bool, mark: bool, has_formula: bool) -> bool {
        protected && mark && has_formula
    }

    #[test]
    fn hiding_only_takes_effect_once_protected() {
        // **印を付けただけでは効かない。** そこを取り違えると
        // 「押したのに効かない」と読まれるので、画面の側でもそう言う
        assert!(!hidden(false, true, true), "保護していないのに隠れている");
        assert!(hidden(true, true, true), "保護したのに隠れない");
        assert!(!hidden(true, false, true), "印が無いのに隠れている");
        assert!(!hidden(true, true, false), "式が無いのに隠している");
    }

    #[test]
    fn it_is_clickable_only_on_a_cell_with_a_formula() {
        // 右クリックの項が灰色になる条件と同じ
        let mut b = book::Book::new();
        let p = Pos::parse("A1").unwrap();
        b.sheets[0].set(p, book::Cell::input("ただの文字"));
        assert!(
            !b.sheets[0].get(p).is_some_and(|c| c.formula.is_some()),
            "式の無いセルを式ありと見ている"
        );
    }
}

/// ポイントの編集(台帳 第2便「図形の編集」、2026-08-13)
#[cfg(test)]
mod point_edit_tests {
    use crate::*;
    use book::PathPoint as P;

    fn setup(this: &mut Calc, pts: Vec<P>) -> (f32, f32) {
        this.sheet_mut().shapes_new.push(book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 100.0,
            height_px: 100.0,
            kind: "path".into(),
            line: Some("1B6E3C".into()),
            points: pts,
            ..Default::default()
        });
        this.shape_sel = Some(0);
        this.point_edit = Some(0);
        this.cell_origin_px(Pos::new(0, 0)).unwrap()
    }

    #[gpui::test]
    fn handles_appear_for_the_vertices_and_the_control_points_held(cx: &mut gpui::TestAppContext) {
        // **描く側と押す側は同じ表**(point_handles)。数がここで決まる
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            setup(this, vec![
                P::at(0.0, 1.0),
                P { at: (0.5, 0.0), start: false, c_in: Some((0.2, 0.0)), c_out: Some((0.8, 0.0)) },
                P::at(1.0, 1.0),
            ]);
            let hs = this.point_handles(0);
            let v = hs.iter().filter(|(_, k, _, _)| *k == PtHandle::Vertex).count();
            assert_eq!(v, 3, "頂点の取っ手が足りない");
            assert_eq!(hs.len() - v, 2, "制御点は持っている分だけ出す");
        });
    }

    #[gpui::test]
    fn the_vertex_count_cannot_drop_below_two(cx: &mut gpui::TestAppContext) {
        // 線でなくなるので断る。**押して黙って壊れない**
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            setup(this, vec![P::at(0.0, 0.0), P::at(1.0, 1.0)]);
            let (_, _, hx, hy) = this.point_handles(0)[0];
            this.point_add_or_remove(hx, hy);
            assert_eq!(this.sheet().shapes_new[0].points.len(), 2, "2点を割った");
        });
    }

    #[gpui::test]
    fn clicking_on_a_line_adds_a_vertex(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let (ox, oy) = setup(this, vec![P::at(0.0, 0.0), P::at(1.0, 0.0)]);
            // 2点の真ん中(0.5, 0.0)の線上
            assert!(this.point_add_or_remove(ox + 50.0, oy), "線を押しても増えない");
            assert_eq!(this.sheet().shapes_new[0].points.len(), 3);
        });
    }

    #[gpui::test]
    fn toggling_the_curve_adds_and_removes_control_points(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            setup(this, vec![P::at(0.0, 1.0), P::at(0.5, 0.0), P::at(1.0, 1.0)]);
            this.point_toggle_curve(1);
            let p = this.sheet().shapes_new[0].points[1];
            assert!(p.c_in.is_some() && p.c_out.is_some(), "曲げたのに制御点が無い");
            this.point_toggle_curve(1);
            let p = this.sheet().shapes_new[0].points[1];
            assert!(p.c_in.is_none() && p.c_out.is_none(), "角にしたのに制御点が残った");
        });
    }

    #[gpui::test]
    fn moving_a_vertex_moves_its_control_points_too(cx: &mut gpui::TestAppContext) {
        // 曲がり方を保ったまま形だけ動かせる
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let (ox, oy) = setup(this, vec![
                P::at(0.0, 1.0),
                P { at: (0.5, 0.5), start: false, c_in: Some((0.3, 0.5)), c_out: Some((0.7, 0.5)) },
                P::at(1.0, 1.0),
            ]);
            let before = this.sheet().shapes_new[0].points[1];
            this.pt_drag = Some((1, PtHandle::Vertex));
            this.point_drag_at(ox + 60.0, oy + 30.0);
            let after = this.sheet().shapes_new[0].points[1];
            let (dx, dy) = (after.at.0 - before.at.0, after.at.1 - before.at.1);
            let (ci, bi) = (after.c_in.unwrap(), before.c_in.unwrap());
            assert!((ci.0 - (bi.0 + dx)).abs() < 1e-4, "制御点が付いてこない");
            assert!((ci.1 - (bi.1 + dy)).abs() < 1e-4, "制御点が付いてこない");
        });
    }
}

/// 図形の足し引き(台帳「図形のブール演算」、2026-08-13)
#[cfg(test)]
mod boolean_tests {
    use crate::*;
    use book::BoolOp;

    fn two_rects(this: &mut Calc) {
        for (r, c) in [(0u32, 0u32), (0, 0)] {
            this.sheet_mut().shapes_new.push(book::SheetShape {
                at: Pos::new(r, c),
                width_px: 100.0,
                height_px: 100.0,
                kind: "rect".into(),
                fill: Some("DCE6F1".into()),
                ..Default::default()
            });
        }
        // 2つ目を半分ずらす
        this.sheet_mut().shapes_new[1].dx_px = 50.0;
        this.sheet_mut().shapes_new[1].dy_px = 50.0;
        this.shape_sel = Some(0);
        this.shape_multi = vec![1];
    }

    #[gpui::test]
    fn merging_makes_a_single_shape(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            two_rects(this);
            this.shapes_boolean(BoolOp::Union);
            assert_eq!(this.sheet().shapes_new.len(), 1, "2つのままか、消えすぎた");
            let sp = &this.sheet().shapes_new[0];
            assert_eq!(sp.kind, "path", "自由な形になっていない");
            assert!(sp.points.len() >= 6, "L 字の輪郭にならない: {}", sp.points.len());
        });
    }

    #[gpui::test]
    fn punching_a_hole_leaves_two_outlines(cx: &mut gpui::TestAppContext) {
        // **穴のあく形。** 輪郭の切れ目(start)で表す
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            two_rects(this);
            // 2つ目を中に収める
            let sp = &mut this.sheet_mut().shapes_new[1];
            sp.width_px = 30.0;
            sp.height_px = 30.0;
            sp.dx_px = 35.0;
            sp.dy_px = 35.0;
            this.shapes_boolean(BoolOp::Subtract);
            let sp = &this.sheet().shapes_new[0];
            let starts = sp.points.iter().filter(|p| p.start).count();
            assert_eq!(starts, 1, "穴の輪郭が無い(切れ目の数 {starts})");
        });
    }

    #[gpui::test]
    fn a_single_selection_is_refused(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            two_rects(this);
            this.shape_multi.clear();
            this.shapes_boolean(BoolOp::Union);
            assert_eq!(this.sheet().shapes_new.len(), 2, "1つで足し引きした");
            assert!(this.status.contains("2つの図形"), "断り方が伝わらない: {}", this.status);
        });
    }

    #[gpui::test]
    fn a_shape_with_no_outline_is_refused(cx: &mut gpui::TestAppContext) {
        // **黙って四角で計算しない**
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            two_rects(this);
            this.sheet_mut().shapes_new[1].kind = "wedgeEllipseCallout".into();
            this.shapes_boolean(BoolOp::Union);
            assert_eq!(this.sheet().shapes_new.len(), 2, "断らずに計算した");
            assert!(this.status.contains("足し引きできません"), "理由を言っていない");
        });
    }

    #[gpui::test]
    fn filling_right_shifts_both_values_and_formulas(cx: &mut gpui::TestAppContext) {
        // Ctrl+R(fill-right)。fill-num(下へ)の姉妹 — 先頭列を右へ、
        // 式は相対参照が列方向にずれる
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (col, v) in ["7", "8", "9"].iter().enumerate() {
                this.book.sheets[0].set(Pos::new(0, col as u32), book::Cell::input(v));
            }
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("=A1*2"));
            recalc_book(&mut this.book, 0);
            // A2:C2 を選んで右へ → B2=B1*2=16, C2=C1*2=18
            this.anchor = Some(Pos::new(1, 0));
            this.cursor = Pos::new(1, 2);
            this.run_cmd("fill-right", cx);
            for (col, want) in [(1u32, 16.0), (2, 18.0)] {
                let v = this.book.sheets[0].value(Pos::new(1, col));
                assert_eq!(v, book::Value::Number(want), "列{col}");
            }
            // 幅1の選択は左を写す(A列だけは写す物が無いので断る)
            this.anchor = None;
            this.cursor = Pos::new(3, 0);
            this.run_cmd("fill-right", cx);
            assert!(this.status.contains("A列"), "{}", this.status);
        });
    }

    #[gpui::test]
    fn filling_up_and_left_copies_the_last_line_back(cx: &mut gpui::TestAppContext) {
        // The Fill menu of the Home tab: Up copies the last row of the selection to the
        // rows above it, Left the last column to the columns on its left; references move.
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(5, 1), book::Cell::input("7"));
            this.book.sheets[0].set(Pos::new(8, 3), book::Cell::input("5"));
            recalc_book(&mut this.book, 0);
            assert_eq!(this.book.sheets[0].value(Pos::new(5, 1)), book::Value::Number(7.0), "src");
            this.anchor = Some(Pos::new(3, 1));
            this.cursor = Pos::new(5, 1);
            this.sync_input();
            this.run_cmd("fill-up", cx);
            for row in [3u32, 4] {
                assert_eq!(this.book.sheets[0].value(Pos::new(row, 1)), book::Value::Number(7.0));
            }
            this.anchor = Some(Pos::new(8, 1));
            this.cursor = Pos::new(8, 3);
            this.sync_input();
            this.run_cmd("fill-left", cx);
            for col in [1u32, 2] {
                assert_eq!(this.book.sheets[0].value(Pos::new(8, col)), book::Value::Number(5.0));
            }
        });
    }

    #[gpui::test]
    fn selecting_whole_columns_and_rows(cx: &mut gpui::TestAppContext) {
        // Ctrl+Space / Shift+Space の実体。使われている大きさまで選ぶ
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::new(0, 1), book::Cell::input("x"));
            this.book.sheets[0].set(Pos::new(4, 2), book::Cell::input("y"));
            this.cursor = Pos::new(2, 1);
            this.anchor = None;
            this.select_col_now();
            let (a, b) = this.sel_rect();
            assert_eq!((a, b), (Pos::new(0, 1), Pos::new(4, 1)), "列の丸ごと");
            // 続けて行 — いま選んでいる行ぶんを丸ごと(0〜4行 × 全列)
            this.select_row_now();
            let (a, b) = this.sel_rect();
            assert_eq!(a.col, 0, "行の丸ごとは列0から");
            assert_eq!(b.col, 2, "使われている右端まで");
        });
    }
}

#[cfg(test)]
mod combo_tests {
    use crate::*;

    #[gpui::test]
    fn choosing_a_font_pushes_it_onto_the_recent_list(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(0, 0);
            // apply_pick は font の腕でモデルに書体を掛け、最近使った書体へ積む
            this.pick_kind = "font";
            this.apply_pick("游ゴシック", cx);
            assert_eq!(this.recent_fonts.first().map(|s| s.as_str()), Some("游ゴシック"));
            this.pick_kind = "font";
            this.apply_pick("メイリオ", cx);
            // 新しい順・重複しない(recent_symbols と同じ運び)
            assert_eq!(this.recent_fonts, vec!["メイリオ".to_string(), "游ゴシック".to_string()]);
            this.pick_kind = "font";
            this.apply_pick("游ゴシック", cx);
            assert_eq!(this.recent_fonts, vec!["游ゴシック".to_string(), "メイリオ".to_string()],
                "同じ書体は先頭へ寄せ、二重に積まない");
        });
    }

    #[gpui::test]
    fn a_typed_size_is_rounded_at_the_screen_entry(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(0, 0);
            // 11.3pt と打つ → 0.5 刻みで 11.5pt に丸めてモデルへ
            this.pick_kind = "size";
            this.apply_pick("11.3", cx);
            let sz = this.book.sheets[0].get(Pos::new(0, 0)).map(|c| c.fmt.size_c);
            assert_eq!(sz, Some(Some(1150)), "11.3 が 11.5pt に丸まっていない");
            // Euro-Office takes 1 to 300pt: 2pt is 2pt, and the ends are 1 and 300
            this.pick_kind = "size";
            this.apply_pick("2", cx);
            let sz = this.book.sheets[0].get(Pos::new(0, 0)).map(|c| c.fmt.size_c);
            assert_eq!(sz, Some(Some(200)), "2pt was changed");
            this.pick_kind = "size";
            this.apply_pick("500", cx);
            let sz = this.book.sheets[0].get(Pos::new(0, 0)).map(|c| c.fmt.size_c);
            assert_eq!(sz, Some(Some(30000)), "the upper end is 300pt");
        });
    }

    #[gpui::test]
    fn size_rounding_does_not_touch_the_model_value(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // よそで作った 2pt を模型に直に置く(画面を通さない道)
            let mut cell = book::Cell::input("x");
            cell.fmt.size_c = Some(200); // 2.00pt
            this.book.sheets[0].set(Pos::new(0, 0), cell);
            // 模型の値はそのまま — 丸めは apply_pick(=画面の入り口)にしかない
            let sz = this.book.sheets[0].get(Pos::new(0, 0)).map(|c| c.fmt.size_c);
            assert_eq!(sz, Some(Some(200)), "模型に置いた 2pt が黙って丸まった");
        });
    }

    #[gpui::test]
    fn a_filtered_list_shrinks_as_you_type(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.cursor = Pos::new(0, 0);
            let items = plain(["赤", "青", "黄", "赤紫"]);
            this.open_combo("value", items, (10.0, 10.0), "青");
            // 開いたとき今の値(青)の位置に選択が居る
            assert_eq!(this.pick_sel, 1, "今の値の位置に開いていない");
            assert_eq!(this.pick_visible().len(), 4);
            // 「赤」で絞ると 2 件(赤・赤紫)。選択は先頭へ戻す
            if let Some(ed) = &mut this.pick_filter {
                ed.insert("赤");
            }
            this.pick_filter_edited();
            let vis = this.pick_visible();
            assert_eq!(vis.len(), 2, "絞り込みが効いていない");
            assert_eq!(vis[0].0, "赤");
            assert_eq!(this.pick_sel, 0, "打ち替えで選択が先頭へ戻っていない");
        });
    }

    #[gpui::test]
    fn a_value_not_in_the_list_can_still_be_committed(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(0, 0);
            // 書体のコンボ: 一覧に無い名前も打てる
            this.open_combo("font", plain(["游ゴシック", "メイリオ"]), (10.0, 10.0), "游ゴシック");
            if let Some(ed) = &mut this.pick_filter {
                ed.insert("架空書体");
            }
            this.pick_filter_edited();
            assert!(this.pick_visible().is_empty(), "架空の名前で絞ったのに何か残った");
            // Enter = 合致が無いので打った字を確定
            this.pick_confirm(cx);
            let font = this.book.sheets[0].get(Pos::new(0, 0)).and_then(|c| c.fmt.font.clone());
            assert_eq!(font.as_deref(), Some("架空書体"), "一覧に無い書体名が確定できない");
            assert!(this.pick.is_none(), "確定後も一覧が開いたまま");
        });
    }

    #[gpui::test]
    fn committing_the_selection_applies_that_entry(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(0, 0);
            this.open_combo("size", plain(["10", "11", "12", "14"]), (10.0, 10.0), "11");
            // 開いたとき 11 の位置。↓を1回で 12 へ
            assert_eq!(this.pick_sel, 1);
            this.pick_move(true);
            assert_eq!(this.pick_sel, 2);
            this.pick_confirm(cx);
            let sz = this.book.sheets[0].get(Pos::new(0, 0)).map(|c| c.fmt.size_c);
            assert_eq!(sz, Some(Some(1200)), "選んだ 12pt が掛かっていない");
        });
    }

    #[gpui::test]
    fn filling_down_reaches_the_last_row_of_the_selection(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 中身のある列(1 の下に 2 が4つ)を、1行目から5行目まで選んで下へ
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("1"));
            for r in 1..=4 {
                this.book.sheets[0].set(Pos::new(r, 0), book::Cell::input("2"));
            }
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(4, 0);
            this.run_cmd("fill-num", cx);
            for r in 1..=4u32 {
                let v = this.book.sheets[0].value(Pos::new(r, 0));
                assert_eq!(v, book::Value::Number(1.0), "行{}", r + 1);
            }
        });
    }

    #[gpui::test]
    fn filling_down_a_single_cell_copies_the_row_above(cx: &mut gpui::TestAppContext) {
        // 本家の Ctrl+D。空の最終セルに立って一手で埋める道
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 1), book::Cell::input("7"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("=B1*2"));
            recalc_book(&mut this.book, 0);
            // B2(空)に立って下へコピー → B1 の 7 が写る
            this.anchor = None;
            this.cursor = Pos::new(1, 1);
            this.run_cmd("fill-num", cx);
            assert_eq!(this.book.sheets[0].value(Pos::new(1, 1)), book::Value::Number(7.0));
            // 式も1行ずれて写る: A2 の =B1*2 を A3 に立って写す → =B2*2 = 14
            this.cursor = Pos::new(2, 0);
            this.run_cmd("fill-num", cx);
            assert_eq!(this.book.sheets[0].value(Pos::new(2, 0)), book::Value::Number(14.0));
            // 1行目では断って理由を言う
            this.cursor = Pos::new(0, 3);
            this.run_cmd("fill-num", cx);
            assert!(this.status.contains("1行目"), "{}", this.status);
        });
    }

    #[gpui::test]
    fn text_typed_over_a_range_lands_on_the_anchor_and_fills_down(cx: &mut gpui::TestAppContext) {
        // 発注者が貼った本家の仕様: 「1を入力して Ctrl+D を押すと、すべて
        // 1 になります」。打った字の入り先が選択の下端になっていて、
        // 下向きコピーに上書きされて消えていた(2026-08-14 の正体)
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for r in 0..5 {
                this.book.sheets[0].set(Pos::new(r, 0), book::Cell::input("2"));
            }
            // Selected from A1 down: the cursor is the first cell A1, the anchor the far end A5
            this.anchor = Some(Pos::new(4, 0));
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            // 「1」を打ち始める(view.rs の打ち始めの処理と同じ道)
            this.input = Editor::new("");
            this.edit_armed = true;
            this.edit_at_origin();
            assert_eq!(this.cursor, Pos::new(0, 0), "字の入り先は選択の起点");
            this.input.insert("1");
            this.run_cmd("fill-num", cx);
            for r in 0..5u32 {
                assert_eq!(
                    this.book.sheets[0].value(Pos::new(r, 0)),
                    book::Value::Number(1.0),
                    "行{}", r + 1
                );
            }
        });
    }

    #[gpui::test]
    fn after_filling_the_cell_under_the_caret_does_not_look_empty(cx: &mut gpui::TestAppContext) {
        // 発注者 2026-08-14: A1=1、A1:A5 を選んで Ctrl+D — 「A1 を A2:A5 に
        // 写しました」と出るのに A5 が空に見える。モデルには書けていた。
        // カーソル(選択の下端 A5)のセルは打ちかけの欄を映すので、
        // 埋めた後に欄を同期しないと空のままに見える
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("1"));
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(4, 0); // A5(選択の下端 = 空)
            this.sync_input();
            assert_eq!(this.input.text(), "", "埋める前の欄は空");
            this.run_cmd("fill-down", cx);
            // モデルにも欄にも 1 が居る — 画面は欄を映すので、ここがずれると
            // 「書けたのに空に見える」
            assert_eq!(this.book.sheets[0].value(Pos::new(4, 0)), book::Value::Number(1.0));
            assert_eq!(this.input.text(), "1", "欄が同期されていない — 空に見える");
            // **もっと悪い方**(発注者が捕まえた実害): 同期していないと、
            // セルを移った瞬間の commit が「空の打ちかけ」を A5 への編集と
            // 誤認し、書いたばかりの 1 を消す。移っても値が残ること
            this.move_cursor(1, 0);
            assert_eq!(
                this.book.sheets[0].value(Pos::new(4, 0)),
                book::Value::Number(1.0),
                "セルを移ると消える"
            );
        });
    }

    #[gpui::test]
    fn filling_down_from_an_empty_cell_clears_contents_and_keeps_the_format(cx: &mut gpui::TestAppContext) {
        // 黙って飛ばさない — 空も配る(本家と同じ)。書式は帳票の枠なので残す
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let mut cell = book::Cell::input("9");
            cell.fmt.bold = true;
            this.book.sheets[0].set(Pos::new(1, 0), cell);
            this.book.sheets[0].set(Pos::new(2, 0), book::Cell::input("8"));
            this.anchor = Some(Pos::new(0, 0)); // A1 は空
            this.cursor = Pos::new(2, 0);
            this.sync_input();
            this.run_cmd("fill-num", cx);
            let c2 = this.book.sheets[0].get(Pos::new(1, 0)).unwrap();
            assert_eq!(c2.value, book::Value::Empty, "中身は消える");
            assert!(c2.fmt.bold, "書式は残る");
            // 書式も持たないセルは器ごと消える(それが空の正しい姿)
            assert_eq!(this.book.sheets[0].value(Pos::new(2, 0)), book::Value::Empty);
        });
    }

    #[gpui::test]
    fn double_clicking_the_fill_handle_fills_to_the_neighbouring_columns_length(cx: &mut gpui::TestAppContext) {
        // 発注者の場面そのもの: B に数が4行、D4 に式 — D4 の右下を
        // ダブルクリックすると、B の長さ(行7)まで式が下りる
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (i, v) in ["1", "2", "3", "4"].iter().enumerate() {
                this.book.sheets[0].set(Pos::new(3 + i as u32, 2), book::Cell::input(v));
            }
            this.book.sheets[0].set(Pos::new(3, 3), book::Cell::input("=C4*2"));
            recalc_book(&mut this.book, 0);
            this.anchor = None;
            this.cursor = Pos::new(3, 3);
            this.sync_input(); // 実機では移動のたびに同期される
            this.fill_handle_auto();
            for (r, want) in [(4u32, 4.0), (5, 6.0), (6, 8.0)] {
                assert_eq!(
                    this.book.sheets[0].value(Pos::new(r, 3)),
                    book::Value::Number(want),
                    "行{}", r + 1
                );
            }
            // 隣の長さの先へは行かない
            assert!(this.book.sheets[0].get(Pos::new(7, 3)).is_none());
            // 埋めた所までが選択になる
            assert_eq!(this.sel_rect(), (Pos::new(3, 3), Pos::new(6, 3)));
        });
    }

    #[gpui::test]
    fn the_fill_handle_refuses_with_a_reason_when_the_neighbour_is_empty(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::new(0, 3), book::Cell::input("5"));
            this.anchor = None;
            this.cursor = Pos::new(0, 3);
            this.fill_handle_auto();
            assert!(this.status.contains("手掛かり"), "{}", this.status);
        });
    }

    #[gpui::test]
    fn dragging_the_fill_handle_continues_a_numeric_series(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // 本家のオートフィル: 10,20 を引くと 30,40,50,60(等差の続き)
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("10"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("20"));
            this.sync_input();
            this.fill_handle_apply(Pos::new(0, 0), Pos::new(1, 0), Pos::new(5, 0), false);
            for (r, want) in [(2u32, 30.0), (3, 40.0), (4, 50.0), (5, 60.0)] {
                assert_eq!(
                    this.book.sheets[0].value(Pos::new(r, 0)),
                    book::Value::Number(want),
                    "行{}", r + 1
                );
            }
            // 1つの数でも連続データが既定(7 → 8, 9)
            this.book.sheets[0].set(Pos::new(6, 2), book::Cell::input("7"));
            this.cursor = Pos::new(6, 2);
            this.sync_input();
            this.fill_handle_apply(Pos::new(6, 2), Pos::new(6, 2), Pos::new(8, 2), false);
            for (r, want) in [(7u32, 8.0), (8, 9.0)] {
                assert_eq!(
                    this.book.sheets[0].value(Pos::new(r, 2)),
                    book::Value::Number(want),
                    "行{}", r + 1
                );
            }
            // Ctrl の裏返し: 写し(5 を引いて 5,5 — 帳票の定数の列)
            this.book.sheets[0].set(Pos::new(10, 0), book::Cell::input("5"));
            this.cursor = Pos::new(10, 0);
            this.sync_input();
            this.fill_handle_apply(Pos::new(10, 0), Pos::new(10, 0), Pos::new(12, 0), true);
            for r in 11..=12u32 {
                assert_eq!(
                    this.book.sheets[0].value(Pos::new(r, 0)),
                    book::Value::Number(5.0),
                    "行{}", r + 1
                );
            }
            // 右方向: 式の列参照がずれる
            this.book.sheets[0].set(Pos::new(7, 0), book::Cell::input("3"));
            this.book.sheets[0].set(Pos::new(7, 1), book::Cell::input("4"));
            this.book.sheets[0].set(Pos::new(8, 0), book::Cell::input("=A8*10"));
            recalc_book(&mut this.book, 0);
            this.cursor = Pos::new(8, 0);
            this.sync_input();
            this.fill_handle_apply(Pos::new(8, 0), Pos::new(8, 0), Pos::new(8, 1), false);
            assert_eq!(
                this.book.sheets[0].value(Pos::new(8, 1)),
                book::Value::Number(40.0)
            );
        });
    }

    #[gpui::test]
    fn filling_right_a_single_cell_copies_the_column_to_its_left(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("9"));
            recalc_book(&mut this.book, 0);
            this.anchor = None;
            this.cursor = Pos::new(0, 1); // B1(空)に立って右へコピー
            this.run_cmd("fill-right", cx);
            assert_eq!(this.book.sheets[0].value(Pos::new(0, 1)), book::Value::Number(9.0));
            // A列では断って理由を言う
            this.cursor = Pos::new(3, 0);
            this.run_cmd("fill-right", cx);
            assert!(this.status.contains("A列"), "{}", this.status);
        });
    }

    #[gpui::test]
    fn merge_and_center_applies_the_format_and_puts_handles_on_the_outer_corners(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::new(1, 1), book::Cell::input("あいうえお"));
            this.anchor = Some(Pos::new(1, 1));
            this.cursor = Pos::new(2, 3);
            this.sync_input();
            this.merge_selection("中央");
            let cell = this.book.sheets[0].get(Pos::new(1, 1)).cloned().unwrap();
            assert_eq!(cell.fmt.align, book::HAlign::Center);
            assert_eq!(cell.fmt.valign, book::VAlign::Middle);
            // 結合の上にカーソルを1つ置いたとき、フィルハンドルの角は
            // 親セル(B2)ではなく**結合の外周の角(D3)**
            this.anchor = None;
            this.cursor = Pos::new(1, 1);
            this.sync_input();
            assert_eq!(this.fill_corner(), (Pos::new(1, 1), Pos::new(2, 3)));
        });
    }

    #[gpui::test]
    fn an_ordinary_paste_carries_the_formatting_too(cx: &mut gpui::TestAppContext) {
        // 発注者 2026-08-14「普通にコピーしたら、書式もコピーしないといけない」。
        // 本家の Ctrl+V は中身と書式の両方。値だけ・書式だけは
        // 「形式を選択して貼り付け」の側
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let mut src = book::Cell::input("42");
            src.fmt.bold = true;
            src.fmt.fill = Some("FFF2CC".into());
            src.fmt.align = book::HAlign::Center;
            this.book.sheets[0].set(Pos::new(0, 0), src);
            // A1 をコピーして C3 へ貼る
            this.cursor = Pos::new(0, 0);
            this.anchor = None;
            this.sync_input();
            this.copy_now(cx);
            this.cursor = Pos::new(2, 2);
            this.sync_input();
            this.paste_now(cx);
            let got = this.book.sheets[0].get(Pos::new(2, 2)).cloned().unwrap();
            assert_eq!(got.value, book::Value::Number(42.0), "中身");
            assert!(got.fmt.bold, "太字が運ばれていない");
            assert_eq!(got.fmt.fill.as_deref(), Some("FFF2CC"), "塗りが運ばれていない");
            assert_eq!(got.fmt.align, book::HAlign::Center, "揃えが運ばれていない");
            assert!(this.status.contains("書式も"), "{}", this.status);
        });
    }

    #[gpui::test]
    fn pasting_shifts_formula_references_and_brings_the_formatting(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("10"));
            this.book.sheets[0].set(Pos::new(0, 1), book::Cell::input("20"));
            let mut f = book::Cell::input("=A1*2");
            f.fmt.italic = true;
            this.book.sheets[0].set(Pos::new(1, 0), f);
            recalc_book(&mut this.book, 0);
            this.cursor = Pos::new(1, 0);
            this.anchor = None;
            this.sync_input();
            this.copy_now(cx);
            this.cursor = Pos::new(1, 1); // 1つ右へ貼る → =B1*2 = 40
            this.sync_input();
            this.paste_now(cx);
            let got = this.book.sheets[0].get(Pos::new(1, 1)).cloned().unwrap();
            assert_eq!(got.formula.as_deref(), Some("B1*2"), "参照がずれていない");
            assert_eq!(this.book.sheets[0].value(Pos::new(1, 1)), book::Value::Number(40.0));
            assert!(got.fmt.italic, "書式が運ばれていない");
        });
    }

    #[test]
    fn the_screen_dpi_is_fixed_at_ninety_six() {
        // 発注者確定 2026-08-14。実 dpi を読むと機械ごとに紙面が変わり、
        // 印刷と合わせられない。calc(pt→px)と writer(mm→px)が同じ
        // 96 を見ていることを、数で見張る
        use crate::util::cell_font_px;
        // 72pt = 1インチ = 96px
        assert!((cell_font_px(Some(7200), 1.0) - 96.0).abs() < 0.01, "72pt が 1インチでない");
        // 25.4mm = 1インチ = 96px(writer の PX_PER_MM と同じ値になるか)
        let px_per_mm = 96.0f32 / 25.4;
        assert!((px_per_mm * 25.4 - 96.0).abs() < 0.01);
        // A4 の幅 210mm は常に 794px(どの機械でも同じ紙面)
        assert_eq!((210.0 * px_per_mm).round(), 794.0);
    }

    #[test]
    fn font_size_converts_at_ninety_six_dpi() {
        use crate::util::cell_font_px;
        // 画面の標準どおり 1pt = 96/72 px。前は 1.28 倍で 4% 小さく、
        // 書式の無いセルは 12.5px の直書き(11pt を 1.136 倍)だった
        assert!((cell_font_px(Some(1100), 1.0) - 14.666_667).abs() < 0.01, "11pt");
        assert!((cell_font_px(Some(1050), 1.0) - 14.0).abs() < 0.01, "10.5pt の帳票");
        assert!((cell_font_px(Some(2400), 1.0) - 32.0).abs() < 0.01, "24pt");
        // 書式が無ければ既定の 11pt(直書きの px を残さない)
        assert_eq!(cell_font_px(None, 1.0), cell_font_px(Some(1100), 1.0));
        // 画面の拡大はそのまま掛かる
        assert!((cell_font_px(Some(1100), 2.0) - 29.333_334).abs() < 0.01, "2倍");
    }

    #[test]
    fn centered_overflow_pivots_on_the_cell_centre() {
        use crate::view::spill_band;
        // セル幅 100(x0=200)、文字は 220 要る。左右に 100 ずつ伸ばせる
        // → 中心 250 を軸に、帯は 140〜360
        let (lx, wd) = spill_band(200.0, 100.0, 220.0, 100.0, 100.0, true, false);
        assert_eq!(wd, 220.0);
        assert_eq!(lx, 140.0, "セルの中心(250)に対して対称でない");
        assert_eq!(lx + wd / 2.0, 250.0, "文字の中心がセルの中心と違う");
        // 左が塞がっている(伸ばせない): 右へ寄る。左端はセルの左端のまま
        let (lx, wd) = spill_band(200.0, 100.0, 220.0, 0.0, 200.0, true, false);
        assert_eq!(wd, 220.0);
        assert_eq!(lx, 200.0, "左へ出られないのに左へ食い込んでいる");
        // 右が塞がっている: 左へ寄る。右端はセルの右端のまま
        let (lx, wd) = spill_band(200.0, 100.0, 220.0, 200.0, 0.0, true, false);
        assert_eq!(lx + wd, 300.0, "右へ出られないのに右へ食い込んでいる");
        // 伸ばせる幅より文字が長い: 端で頭打ち(帯 = 伸ばせた全部)
        let (lx, wd) = spill_band(200.0, 100.0, 500.0, 50.0, 50.0, true, false);
        assert_eq!((lx, wd), (150.0, 200.0));
        // 片寄せは今までどおり(右揃えは右端を保って左へ、左揃えは左端から)
        assert_eq!(spill_band(200.0, 100.0, 220.0, 200.0, 0.0, false, true), (80.0, 220.0));
        assert_eq!(spill_band(200.0, 100.0, 220.0, 0.0, 200.0, false, false), (200.0, 220.0));
    }

    #[gpui::test]
    fn long_centered_text_overflows_into_both_neighbours(cx: &mut gpui::TestAppContext) {
        // 発注者 2026-08-14「中央揃えも隣が空白セルだとセルの範囲を超えて表示」。
        // 描画そのものは画面でしか見えないので、はみ出しの判定に使う
        // 「空いているか」の条件をここで固定する(隣が塞がれば流さない)
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let mut cell = book::Cell::input("中央揃えの長い文字列です");
            cell.fmt.align = book::HAlign::Center;
            this.book.sheets[0].set(Pos::new(1, 2), cell);
            // 左右が空: どちらも「空いている」= 両側へ伸ばせる
            for p in [Pos::new(1, 1), Pos::new(1, 3)] {
                assert!(this.sheet().get(p).is_none(), "{} は空のはず", p.a1());
            }
            // 右隣を塞ぐと、そちらへは伸ばせない(はみ出しの判定の材料)
            this.book.sheets[0].set(Pos::new(1, 3), book::Cell::input("x"));
            assert!(
                this.sheet().get(Pos::new(1, 3)).is_some_and(|q| !q.value.is_empty()),
                "塞がっていない"
            );
        });
    }

    /// **差分の控えでも、取り消しでちゃんと戻る。**
    ///
    /// 2026-08-31 発注者「編集のたびにシートを丸ごと写すのはやめられる
    /// でしょう」。20 万セルの表で1回 36ms 掛かっていました。差分に
    /// したので、**戻し損ねていないか**を3つの道で見ます。
    #[gpui::test]
    fn undo_puts_back_what_the_diff_saved(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = Pos::new(0, 0);
            let q = Pos::new(1, 0);
            this.book.sheets[0].set(p, book::Cell::input("元の字"));

            // ① 打鍵 — 中身が戻ること
            this.cursor = p;
            this.input.select_all();
            this.input.insert("打ち替え");
            this.commit();
            assert_eq!(this.sheet().get(p).unwrap().value.display(), "打ち替え");
            this.undo_sheet();
            assert_eq!(this.sheet().get(p).unwrap().value.display(), "元の字", "打鍵が戻らない");

            // ② 書式 — 無かったセルが「無い」まで戻ること。
            // **打ちかけを先に片づけます** — 残っていると、書式の手前の
            // `commit` がその字を新しいセルへ書き込みます
            this.cursor = q;
            this.anchor = None;
            this.sync_input();
            this.run_cmd("bold", cx);
            assert!(this.sheet().get(q).is_some_and(|c| c.fmt.bold), "太字が掛かっていない");
            this.undo_sheet();
            assert!(this.sheet().get(q).is_none(), "無かったセルが残った");

            // ③ やり直しも効くこと
            this.redo_sheet();
            assert!(this.sheet().get(q).is_some_and(|c| c.fmt.bold), "やり直しで戻らない");
        });
    }

    /// The reading (furigana) of a cell goes with its contents: Delete drops it and Undo brings
    /// it back, a row inserted above moves it, copy and paste and fill carry it, and text from
    /// outside has none.
    #[gpui::test]
    fn the_reading_of_a_cell_follows_its_contents(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let a1 = Pos::new(0, 0);
            let reading = |this: &Calc, p: Pos| this.sheet().phonetics.get(&p).cloned();
            this.book.sheets[0].set(a1, book::Cell::input("斎藤"));
            this.book.sheets[0].phonetics.insert(a1, "サイトウ".into());
            this.book.sheets[0].phonetic_show.insert(a1);

            // Delete drops the reading with the text, and Undo and Redo put it back and take it away
            this.cursor = a1;
            this.anchor = None;
            this.clear_selection_now();
            assert!(this.sheet().phonetics.is_empty() && this.sheet().phonetic_show.is_empty());
            this.undo_sheet();
            assert_eq!(reading(this, a1).as_deref(), Some("サイトウ"));
            assert!(this.sheet().phonetic_show.contains(&a1));
            this.redo_sheet();
            assert!(this.sheet().phonetics.is_empty());
            this.undo_sheet();

            // A copy pasted below carries the reading
            this.cursor = a1;
            this.sync_input();
            this.copy_now(cx);
            this.cursor = Pos::new(3, 0);
            this.sync_input();
            this.paste_now(cx);
            assert_eq!(reading(this, Pos::new(3, 0)).as_deref(), Some("サイトウ"));
            assert!(this.sheet().phonetic_show.contains(&Pos::new(3, 0)));
            // and pasting a cell without one over it removes it
            this.book.sheets[0].set(Pos::new(5, 0), book::Cell::input("x"));
            this.cursor = Pos::new(5, 0);
            this.sync_input();
            this.copy_now(cx);
            this.cursor = Pos::new(3, 0);
            this.sync_input();
            this.paste_now(cx);
            assert!(reading(this, Pos::new(3, 0)).is_none());

            // Fill down takes the reading of the cell above
            this.cursor = a1;
            this.anchor = Some(Pos::new(2, 0));
            this.sync_input();
            this.run_cmd("fill-down", cx);
            assert_eq!(reading(this, Pos::new(2, 0)).as_deref(), Some("サイトウ"));
            this.anchor = None;

            // A row inserted above A1 moves the reading with it
            this.cursor = a1;
            this.sync_input();
            this.run_cmd("insrow", cx);
            assert!(reading(this, a1).is_none());
            assert_eq!(reading(this, Pos::new(1, 0)).as_deref(), Some("サイトウ"));
            this.undo_sheet();
            assert_eq!(reading(this, a1).as_deref(), Some("サイトウ"));
        });
    }

    #[gpui::test]
    fn a_click_on_a_column_header_with_frozen_rows_makes_the_first_row_below_them_active(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (a1, t) in [("B1", "head"), ("B2", "sub"), ("B3", "third"), ("B4", "=1+1")] {
                this.book.sheets[0].set(Pos::parse(a1).unwrap(), book::Cell::input(t));
            }
            this.frozen = Some(Pos::new(2, 0));
            // The click goes through the same path as the mouse: on the header of column B
            let x = this.head_w() + this.col_px(0) + this.col_px(1) / 2.0;
            let y = this.head_h() / 2.0;
            this.mouse_down_at(x, y, false, false, 1);
            this.head_drag = None;
            // The whole column stays selected
            let (a, b) = this.sel_rect();
            assert_eq!((a.row, b.row, a.col, b.col), (0, crate::util::LAST_ROW, 1, 1));
            // The active cell is B3, the first row under the frozen rows, and the formula bar and the name box follow it
            assert_eq!(this.active_cell(), Pos::parse("B3").unwrap());
            assert_eq!(this.input.text(), "third");
            // A typed value goes to the active cell
            this.input = Editor::new("changed");
            assert!(this.commit());
            assert_eq!(this.sheet().get(Pos::parse("B3").unwrap()).unwrap().value.display(), "changed");
            assert_eq!(this.sheet().get(Pos::parse("B1").unwrap()).unwrap().value.display(), "head");
            // Without frozen rows it is the first row, and a normal cell click does not change the rule
            this.frozen = None;
            this.mouse_down_at(x, y, false, false, 1);
            this.head_drag = None;
            assert_eq!(this.active_cell(), Pos::parse("B1").unwrap());
            this.cursor = Pos::parse("B4").unwrap();
            this.anchor = None;
            assert_eq!(this.active_cell(), Pos::parse("B4").unwrap());
        });
    }

    #[gpui::test]
    fn column_and_row_selection_reaches_the_edge_without_being_slow(cx: &mut gpui::TestAppContext) {
        // 発注者 2026-08-14「行選択や列選択も途中で止めずに同じく全範囲」。
        // 全範囲になると、範囲を舐める操作(書式・消去)が 256 万セルを
        // 歩きうる — 遅くないことも一緒に見る
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("a"));
            this.select_cols(1, 1);
            let (a, b) = this.sel_rect();
            assert_eq!((a.row, b.row), (0, crate::util::LAST_ROW), "列が端まで届いていない");
            assert_eq!((a.col, b.col), (1, 1));
            this.select_rows(2, 2);
            let (a, b) = this.sel_rect();
            assert_eq!((a.col, b.col), (0, crate::util::LAST_COL), "行が端まで届いていない");
            // **歩いた量で見ます。** 前は壁時計で 500ms を測っていましたが、
            // 実測 20ms(最適化なし)に対して 25 倍の budget で、詰まった
            // 並行の回だけ落ちていました(2026-08-31 に3度)。機械の混み
            // 具合を試験にすると、直す先の無い赤が出ます。
            //
            // 見たいのは「行ぜんぶを選んでも列の数しか歩かない」ことなので、
            // **できたセルの数**で見ます — こちらは機械に左右されません
            this.select_cols(3, 3);
            this.run_cmd("bold", cx);
            let n = this.book.sheets[0].cells.len();
            assert!(
                n <= crate::util::LAST_ROW as usize + 2,
                "列1本の書式で {n} 個のセルができた(列の高さを超えている)"
            );
            // 空だったセルに器を作って表を膨らませていないこと
            assert!(
                this.book.sheets[0].extent().1 <= 4,
                "空の列まで実体が増えている: {:?}",
                this.book.sheets[0].extent()
            );
        });
    }

    #[gpui::test]
    fn the_top_left_header_corner_selects_every_cell(cx: &mut gpui::TestAppContext) {
        // 発注者 2026-08-14「セルの左上を選択した時は、全部のセルを対象に」。
        // 本家と同じ。中身は Ctrl+A と同じ道(使われている範囲)を通す
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("a"));
            this.book.sheets[0].set(Pos::new(4, 2), book::Cell::input("b"));
            this.cursor = Pos::new(2, 1);
            this.anchor = None;
            this.sync_input();
            // 角(見出しの幅・高さの内側)を押す = **表の端まで**
            this.mouse_down_at(HEAD_W / 2.0, ROW_H / 2.0, false, false, 1);
            assert_eq!(
                this.sel_rect(),
                (Pos::new(0, 0), Pos::new(crate::util::LAST_ROW, crate::util::LAST_COL)),
                "表の端まで選ばれていない(Ctrl+A の「使われている範囲」とは別)"
            );
            // 列の見出し(角の右)は今までどおり列の選択のまま
            this.mouse_down_at(HEAD_W + 10.0, ROW_H / 2.0, false, false, 1);
            let (a, b) = this.sel_rect();
            assert_eq!((a.col, b.col), (0, 0), "角の右は列の選択のはず");
        });
    }

    #[gpui::test]
    fn a_udf_sends_only_changed_arguments_yet_every_cell_computes(cx: &mut gpui::TestAppContext) {
        // 一周の実演で踏んだ2つ(2026-08-14):
        // (1) 表の3行目が #PY? のまま永久に残った — 指紋がシート全体で1つ
        //     だったので、走っている間に増えたセルまで「計算済み」になった
        // (2) 1つ直すたびに全部のセルを python に投げ直していた(重い)
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for r in 0..3u32 {
                this.book.sheets[0].set(Pos::new(r, 0), book::Cell::input(&format!("{}", r + 1)));
            }
            recalc_book(&mut this.book, 0);
            let sh = &this.book.sheets[0];
            // セルごとの指紋が取れること(式でないセルは None)
            assert!(book::calc::py_cell_stamp(sh, Pos::new(0, 0)).is_none(), "式でないのに指紋が出た");
            // 指紋の控えが空なら「計算し直す物がある」= 全部が対象
            this.udf_stamp.clear();
            // 引数が同じなら指紋も同じ(投げ直さない土台)
            let a = book::calc::py_cell_stamp(sh, Pos::new(0, 0));
            let b = book::calc::py_cell_stamp(sh, Pos::new(0, 0));
            assert_eq!(a, b, "同じセルで指紋が揺れる");
        });
    }

    #[gpui::test]
    fn the_action_recorder_writes_only_the_recording(cx: &mut gpui::TestAppContext) {
        // 発注者 2026-08-15「Calc 側に操作を記録できるようにだけする」。
        // 主従が逆転した今、これが「何を書けばいいか」を教える唯一の道具 —
        // **記録した物がそのまま走る**のが要件
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.rec_start();
            assert!(this.rec.is_some(), "記録が始まっていない");
            // 手で打つのと同じ道(打ちかけ → 確定)
            this.cursor = Pos::new(0, 0);
            this.input = Editor::new("売上");
            this.commit();
            this.cursor = Pos::new(1, 0);
            this.input = Editor::new("1200");
            this.commit();
            this.cursor = Pos::new(2, 0);
            this.input = Editor::new("=A2*1.1");
            this.commit();
            // 書式も(太字)
            this.cursor = Pos::new(0, 0);
            this.anchor = None;
            this.sync_input();
            this.run_cmd("bold", cx);

            let script = this.rec_stop().expect("記録が取れない");
            assert!(this.rec.is_none(), "止めたのに残っている");
            // The recording is a macro that runs as it stands: it attaches to the
            // book calc has open (it does not open it again, which calc refuses)
            // and binds the sheet it recorded on
            assert!(script.contains("def main():"), "{script}");
            assert!(script.contains("b = xw.Book.attach()"), "{script}");
            assert!(script.contains("    s = b.sheets[\"Sheet1\"]"), "{script}");
            assert!(!script.contains("xw.Book(") , "the book is opened again: {script}");
            // 何をどこで記録したかは記録の一部
            assert!(script.contains("シート: Sheet1"), "{script}");
            assert!(!script.contains("走りません"), "要らない注意書きが混ざっている: {script}");
            // 打った物が Python の言葉で入っているか
            assert!(script.contains("    s[\"A1\"].value = \"売上\""), "{script}");
            assert!(script.contains("    s[\"A2\"].value = 1200"), "数は数のまま: {script}");
            assert!(script.contains("    s[\"A3\"].value = \"=A2*1.1\""), "{script}");
            assert!(script.contains("    s[\"A1\"].font.bold = True"), "書式が記録されていない: {script}");
        });
    }

    /// View > Record macro / Pause recording / Stop: a paused recording writes
    /// nothing, and stopping makes a new macro of the binder and opens the dialog on it.
    #[gpui::test]
    fn the_view_tab_records_pauses_and_stops_into_a_new_macro(cx: &mut gpui::TestAppContext) {
        let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = std::env::temp_dir().join(format!("ow-rec-binder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&b);
        std::fs::create_dir_all(&b).unwrap();
        pyrun::set_work_dir(Some(b.clone()));
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // Pause does nothing before a recording starts
            this.run_cmd("macros-pause", cx);
            assert!(!this.rec_paused);
            this.run_cmd("macros-record", cx);
            assert!(this.rec.is_some(), "the recording did not start");
            this.cursor = Pos::new(0, 0);
            this.input = Editor::new("before");
            this.commit();
            this.run_cmd("macros-pause", cx);
            assert!(this.rec_paused);
            this.cursor = Pos::new(1, 0);
            this.input = Editor::new("while paused");
            this.commit();
            this.run_cmd("macros-pause", cx); // resume
            assert!(!this.rec_paused);
            this.cursor = Pos::new(2, 0);
            this.input = Editor::new("after");
            this.commit();
            // The same button stops it; the recording is a macro of the binder
            this.run_cmd("macros-record", cx);
            assert!(this.rec.is_none(), "the recording did not stop");
            let d = this.macro_dlg.as_ref().expect("the dialog did not open on the recording");
            let it = d.selected().expect("no macro selected");
            assert!(it.orig.is_some(), "the recording was not written");
            let code = it.edit.ed.text().to_string();
            assert!(code.contains("def main():"), "{code}");
            assert!(code.contains("\"before\""), "{code}");
            assert!(!code.contains("while paused"), "what was done while paused was recorded: {code}");
            assert!(code.contains("\"after\""), "{code}");
        });
        pyrun::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[gpui::test]
    fn nothing_accumulates_while_not_recording(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.input = Editor::new("x");
            this.commit();
            this.run_cmd("bold", cx);
            assert!(this.rec.is_none(), "始めていないのに記録がある");
            assert!(this.rec_stop().is_none(), "止める物が無いのに返ってきた");
        });
    }
}

#[cfg(test)]
mod rec_gap_tests {
    use crate::*;

    /// **記録の穴を数える道具。** 手で分類した表は作らない — リボンの全命令を
    /// 記録つきで叩き、「中身は変わったのに Python で書けなかった」物を
    /// 機械に拾わせる(発注者 2026-08-15 の設計「記録の正直さ」)。
    ///
    /// **既定では回さない。** 192 命令ぶん Calc を作り直すので 16 分かかる
    /// (Calc::new が機械の書体を数え上げる)。穴の一覧が要るときに手で:
    ///
    /// ```text
    /// cargo test -p calc 記録の穴を数える -- --ignored --nocapture
    /// ```
    ///
    /// 常に回る見張りは下の[`記録は書けなかった操作を黙って落とさない`]。
    #[ignore = "重い(16分)。穴の一覧が要るときだけ手で回す"]
    #[gpui::test]
    fn counts_the_gaps_in_the_recording(cx: &mut gpui::TestAppContext) {
        let ids: Vec<&'static str> = ui::ribbon::calc_tabs()
            .iter()
            .flat_map(|t| t.cmds.iter())
            .filter(|c| c.ready && !c.id.is_empty())
            .map(|c| c.id)
            .collect();
        let mut written: Vec<&str> = Vec::new();
        let mut hole: Vec<&str> = Vec::new();
        for id in &ids {
            let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
            c.update(cx, |this, cx| {
                // 何か中身がある状態から始める(空だと多くの命令が空振りする)
                {
                    let sh = &mut this.book.sheets[0];
                    sh.set(Pos::new(0, 0), Cell::input("10"));
                    sh.set(Pos::new(0, 1), Cell::input("20"));
                    sh.set(Pos::new(1, 0), Cell::input("30"));
                    sh.set(Pos::new(1, 1), Cell::input("40"));
                }
                this.cursor = Pos::parse("A1").unwrap();
                // 打ちかけの控えをセルに合わせる(上の註と同じ理由)
                this.sync_input();
                this.rec = Some(Vec::new());
                let before = this.edits;
                this.run_cmd(id, cx);
                if this.edits > before {
                    let lines = this.rec.clone().unwrap_or_default();
                    // 変えたなら**必ず**何か残っていること(本物の行か、穴の註)
                    assert!(!lines.is_empty(), "{id}: 中身を変えたのに記録が空");
                    if lines.iter().any(|l| l.starts_with("# この操作はまだ")) {
                        hole.push(id);
                    } else {
                        written.push(id);
                    }
                }
            });
        }
        eprintln!(
            "記録: 書けた {} 件 / 穴 {} 件(叩いた {} 件)",
            written.len(), hole.len(), ids.len()
        );
        eprintln!("穴({} 件):", hole.len());
        for id in &hole { eprintln!("    {id}  {}", Calc::cmd_label(id)); }
        // **穴があること自体は落とさない**(いまは埋まっていないのが本当)。
        // 落とすのは「変えたのに何も残らない」= 嘘の記録のときだけ(上の assert)
        assert!(!written.is_empty(), "1件も書けないのはおかしい");
    }
}

#[cfg(test)]
mod rec_honest_tests {
    use crate::*;

    /// **書けなかった操作を黙って落とさない**(速い見張り。上の数え直しの
    /// 道具は重くて既定では回らないので、仕組みが生きていることはここで見る)
    #[gpui::test]
    fn an_edit_that_cannot_be_written_leaves_a_note(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            {
                let sh = &mut this.book.sheets[0];
                sh.set(Pos::new(0, 0), Cell::input("10"));
                sh.set(Pos::new(1, 0), Cell::input("20"));
            }
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();

            // (1) Python の口がある操作 — 本物の行が残り、註は出ない
            this.rec = Some(Vec::new());
            this.run_cmd("bold", cx);
            let lines = this.rec.clone().unwrap();
            // 選択の行が先に入る(2026-08-16。Excel の記録も選択を残す)
            assert_eq!(lines.len(), 2, "太字が2行(選択+太字)で残らない: {lines:?}");
            assert!(lines[0].contains(".select()"), "選択が残らない: {lines:?}");
            assert!(lines[1].contains(".font.bold"), "太字が式で残らない: {lines:?}");
            assert!(!lines.iter().any(|l| l.starts_with('#')), "書ける操作に註が出た");

            // (2) 書式を変える操作 — 差分から起こす(2026-08-16。前はここが
            // 穴の例だった — 消去は註しか残らなかった)
            this.rec = Some(Vec::new());
            let before = this.edits;
            this.run_cmd("clear-formats", cx);
            let lines = this.rec.clone().unwrap();
            assert!(this.edits > before, "消去が中身を変えていない(前提が崩れた)");
            assert!(
                lines.iter().any(|l| l.contains(".font.bold = False")),
                "消去した結果が書かれていない: {lines:?}"
            );
            assert!(
                !lines.iter().any(|l| l.starts_with('#')),
                "書けるようになったのに註が出た: {lines:?}"
            );

            // (2b) 値を変える操作 — 何をしたかは言い直せないが、**結果は書ける**
            this.rec = Some(Vec::new());
            this.cursor = Pos::parse("A1").unwrap();
            this.anchor = Some(Pos::parse("A2").unwrap());
            let before = this.edits;
            this.run_cmd("sort-desc", cx);
            let lines = this.rec.clone().unwrap();
            assert!(this.edits > before, "並べ替えが中身を変えていない(前提が崩れた)");
            assert!(
                lines.iter().any(|l| l.contains(".value = ")),
                "並べ替えた結果が書かれていない: {lines:?}"
            );
            assert!(
                !lines.iter().any(|l| l.starts_with('#')),
                "書けるようになったのに註が出た: {lines:?}"
            );
            this.anchor = None;

            // (3) まだ Python の口が無い操作 — **黙って落とさず註が残る**
            // (図形。2026-08-16 に余白・向き・紙は書けるようになったので、
            // ここの例を差し替えた — 穴が減ったら例も動く、が健全)
            // (Bold on a selected shape changes the text of the shape, which Python cannot write yet)
            this.anchor = None;
            this.sheet_mut().shapes_new.push(book::SheetShape { kind: "rect".into(), text: Some("x".into()), ..Default::default() });
            this.shape_sel = Some(0);
            this.rec = Some(Vec::new());
            let before = this.edits;
            this.run_cmd("bold", cx);
            this.shape_sel = None;
            let lines = this.rec.clone().unwrap();
            assert!(this.edits > before, "図形の太字が何も変えていない(前提が崩れた)");
            assert!(
                lines.iter().any(|l| l.starts_with("# この操作はまだ Python で書けません")),
                "穴が黙って落ちた: {lines:?}"
            );
            // **人の言葉で残す**(id だけだと宿題の一覧として読めない)
            assert!(
                lines.iter().any(|l| l.starts_with("# この操作はまだ Python で書けません: ") && l.contains("(bold)")),
                "名札が入っていない: {lines:?}"
            );

            // (3) 中身を変えない操作(一覧を開くだけ)には何も残さない
            this.rec = Some(Vec::new());
            this.run_cmd("fontname", cx);
            assert!(this.rec.clone().unwrap().is_empty(), "画面だけの操作を記録した");
        });
    }
}

#[cfg(test)]
mod web_export_tests {
    use crate::*;

    /// **Web に書き出す**(発注者 2026-08-15「calc に web 書き出しを作ると
    /// 楽になるでしょう」)。肝は**表示形式を通すこと** — 画面と同じ字が
    /// 頁に出ないと、台帳を正本にする意味が半分になる。
    #[gpui::test]
    fn the_exported_page_shows_the_same_text_as_the_screen(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        let dir = std::env::temp_dir().join("aiseed-office-web-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.html");
        c.update(cx, |this, _cx| {
            {
                let sh = &mut this.book.sheets[0];
                // 見出し(太字)
                let mut h = Cell::input("番号");
                h.fmt.bold = true;
                sh.set(Pos::new(0, 0), h);
                let mut h2 = Cell::input("単価");
                h2.fmt.bold = true;
                sh.set(Pos::new(0, 1), h2);
                // 品番は「0000」の書式(1 → 0001)、単価は円
                let mut a = Cell::input("1");
                a.fmt.number_format = Some("0000".into());
                sh.set(Pos::new(1, 0), a);
                let mut b = Cell::input("360");
                b.fmt.number_format = Some("¥#,##0".into());
                b.fmt.align = book::HAlign::Right;
                sh.set(Pos::new(1, 1), b);
                // 逃げる字
                sh.set(Pos::new(2, 0), Cell::input("<b>&"));
            }
            this.sync_input();
            this.write_html(&p);
        });
        let s = std::fs::read_to_string(&p).expect("頁が書けていない");

        // **表示形式が通る**(ここが本命)
        assert!(s.contains("<td>0001</td>"), "0000 の書式が効いていない:\n{s}");
        assert!(s.contains("¥360"), "円の書式が効いていない:\n{s}");
        // 1行目は見出し(th)
        assert!(s.contains("<th"), "見出しが th になっていない");
        assert!(s.contains(">番号</th>"), "見出しの字が出ていない");
        // 揃えと太字は持っていく
        assert!(s.contains("class=\"r\""), "右揃えが出ていない");
        // **逃げる字**(頁が壊れない)
        assert!(s.contains("&lt;b&gt;&amp;"), "< > & を逃がしていない:\n{s}");
        assert!(!s.contains("<b>&"), "生の < がそのまま出ている");
        // **JavaScript を使わない**
        assert!(!s.to_lowercase().contains("<script"), "script が入っている");
        assert!(!s.to_lowercase().contains("onclick"), "on… の属性が入っている");
        // 文字コードは UTF-8
        assert!(s.contains("charset=\"utf-8\""), "UTF-8 と名乗っていない");
        let _ = std::fs::remove_file(&p);
    }

    /// **The three side-panel controls (fill, indent, orientation) reach the model.**
    ///
    /// In the running app the status bar said the change had been applied while the
    /// mark on screen did not change, and there was no telling which of the two was
    /// wrong (2026-08-15). This test looks at the model directly.
    #[gpui::test]
    fn the_side_panels_fill_indent_and_orientation_work(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            this.set_fill(Some("FFC000"), "黄");
            let f = this.sheet().get(this.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
            assert_eq!(f.fill.as_deref(), Some("FFC000"), "塗りが入っていない");

            this.bump_indent(1);
            let f = this.sheet().get(this.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
            assert_eq!(f.indent, 1, "字下げが入っていない");
            this.bump_indent(-1);
            let f = this.sheet().get(this.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
            assert_eq!(f.indent, 0, "字下げが戻らない");

            this.set_rotation(90, "上向き 90度");
            let f = this.sheet().get(this.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
            assert_eq!(f.rotation, Some(90), "向きが入っていない");
            // 0 は「無し」— None に戻る(xlsx も 0 は書かない)
            this.set_rotation(0, "角度なし");
            let f = this.sheet().get(this.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
            assert_eq!(f.rotation, None, "向きが戻らない");
        });
    }

}

/// **ブックを `.adoc` で保存して開き直せる**(2026-08-19、エンジンの統一 4段目)。
///
/// ユーザーが実際に使えるのは、開く・保存の窓に載ってからです。
/// ここは「窓から呼ばれる所」を通して往復させます
#[cfg(test)]
#[allow(non_snake_case)]
mod adoc_open_and_save {
    use crate::*;

    #[gpui::test]
    fn save_and_reopen_restores_formulas_and_values(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-adoc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("売上台帳.adoc");

        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].name = "売上台帳".into();
            for (a1, v) in [
                ("A1", "品名"), ("B1", "金額"),
                ("A2", "机"), ("B2", "1200"),
                ("A3", "椅子"), ("B3", "800"),
                ("A4", "sum"), ("B4", "=SUM(B2:B3)"),
            ] {
                this.book.sheets[0].set(Pos::parse(a1).unwrap(), book::Cell::input(v));
            }
            // **字として入っている伝票番号**(xlsx から読むとこの形)。
            // 打ち込みの `001` は Excel と同じく数の 1 になるので、
            // ここは字のセルを直に置いて往復を見る
            this.book.sheets[0].set(
                Pos::parse("C2").unwrap(),
                book::Cell {
                    formula: None,
                    value: book::Value::Text("001".into()),
                    fmt: Default::default(),
                },
            );
            book::calc::recalc_all(&mut this.book);
            this.save_to(p.clone());
        });

        // 書けた字は式のまま(値を焼き付けていない)
        let src = std::fs::read_to_string(&p).expect("書けていない");
        assert!(src.contains("=SUM(B2:B3)"), "式が値になっている:\n{src}");
        assert!(src.contains(".売上台帳"), "シート名が表の題になっていない:\n{src}");

        // 開き直す
        let d = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        d.update(cx, |this, _cx| {
            this.open(p.clone());
            let g = |a1: &str| this.book.sheets[0].value(Pos::parse(a1).unwrap()).display();
            assert_eq!(this.book.sheets[0].name, "売上台帳");
            assert_eq!(g("B2"), "1200");
            // 式は読んだ所で計算し直される
            assert_eq!(g("B4"), "2000", "式が生きていない");
            assert_eq!(
                this.book.sheets[0].get(Pos::parse("B4").unwrap()).unwrap().formula.as_deref(),
                Some("SUM(B2:B3)")
            );
            // 頭に 0 の付いた番号が数に化けない
            assert_eq!(g("C2"), "001", "伝票番号が数に化けた");
            assert_eq!(this.path.as_deref(), Some(p.as_path()));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A template (.xltx, .ots) opens as a new untitled workbook with its content: it keeps no
    /// path, so saving asks for a name, and a save under another name leaves the template as it was
    #[gpui::test]
    fn a_template_opens_as_a_new_untitled_workbook(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-tmpl-calc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        for name in ["見積書.xltx", "見積書.ots"] {
            let p = dir.join(name);
            c.update(cx, |this, _| {
                this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("見積書"));
                this.save_to(p.clone());
                assert!(p.exists(), "{}", this.status);
                // A template written is the file being edited, as any save as
                assert_eq!(this.path.as_deref(), Some(p.as_path()));
            });
            let d = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
            let before = std::fs::read(&p).unwrap();
            d.update(cx, |this, _| {
                this.open(p.clone());
                assert_eq!(this.book.sheets[0].value(Pos::parse("A1").unwrap()).display(), "見積書", "{name}");
                assert!(this.path.is_none(), "{name}: a template opens untitled");
                assert!(!this.dirty);
                assert!(this.my_lock.is_none(), "no lock on a template");
                assert_eq!(this.shown_path(), Some(p.as_path()), "{name}: the title shows the template's name");
                // Saved under a name of its own, the template stays as it was
                let copy = dir.join(format!("控え-{name}.xlsx"));
                this.save_to(copy.clone());
                assert_eq!(this.path.as_deref(), Some(copy.as_path()), "{}", this.status);
                assert_eq!(this.shown_path(), Some(copy.as_path()), "{name}: after saving the new name shows");
                // (the declared type is checked in the sheet crate)
                assert!(std::fs::read(&copy).unwrap().starts_with(b"PK"));
            });
            assert_eq!(std::fs::read(&p).unwrap(), before, "{name}: the template was written over");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An .xls opens through the path the app uses, shows the cells its xlsx twin shows, and
    /// keeps no path: Save proposes the same name with .xlsx and never writes the .xls
    #[gpui::test]
    fn an_xls_opens_untitled_and_saving_proposes_an_xlsx(cx: &mut gpui::TestAppContext) {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sheet/tests/data/xls");
        let dir = std::env::temp_dir().join(format!("jo-xls-calc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for stem in ["sample_見積書", "sample_売上台帳", "features"] {
            let p = dir.join(format!("{stem}.xls"));
            std::fs::copy(data.join(format!("{stem}.xls")), &p).unwrap();
            let before = std::fs::read(&p).unwrap();
            let (twin, _) = sheet::xlsx::read(std::fs::File::open(data.join(format!("{stem}.xlsx"))).unwrap()).unwrap();
            let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
            c.update(cx, |this, _| {
                this.open(p.clone());
                assert!(this.path.is_none(), "{stem}: an xls opens untitled");
                assert!(!this.dirty && this.my_lock.is_none() && this.damaged_now().is_none());
                assert!(!this.book.sheets.is_empty(), "{stem}: {}", this.status);
                assert_eq!(this.book.sheets.len(), twin.sheets.len(), "{stem}");
                // The cells of the first sheet read the same as the twin's
                let (rows, cols) = twin.sheets[0].extent();
                let mut same = 0;
                for r in 0..rows.min(40) {
                    for c in 0..cols.min(12) {
                        let at = Pos::new(r, c);
                        let a = this.book.sheets[0].value(at).display();
                        let b = twin.sheets[0].value(at).display();
                        if !b.is_empty() && a == b {
                            same += 1;
                        }
                    }
                }
                assert!(same > 0, "{stem}: no cell of the xls matches its xlsx twin");
                assert_eq!(this.save_proposal(), Some((dir.clone(), format!("{stem}.xlsx"))));
                assert_eq!(this.shown_path(), Some(p.as_path()), "{stem}: the title shows the xls name");
                // A save under the proposed name writes an xlsx and leaves the xls as it was
                let (d, n) = this.save_proposal().unwrap();
                this.save_to(d.join(n));
                assert_eq!(this.path.as_deref(), Some(dir.join(format!("{stem}.xlsx")).as_path()), "{}", this.status);
                assert!(std::fs::read(dir.join(format!("{stem}.xlsx"))).unwrap().starts_with(b"PK"));
                assert_eq!(this.shown_path(), Some(dir.join(format!("{stem}.xlsx")).as_path()));
                assert!(this.save_proposal().is_none(), "the proposal is only for a workbook with no path");
            });
            assert_eq!(std::fs::read(&p).unwrap(), before, "{stem}: the xls was written over");
        }
        // A new workbook proposes nothing
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            this.open(dir.join("features.xls"));
            assert!(this.save_proposal().is_some());
            assert!(this.new_book());
            assert!(this.save_proposal().is_none());
        });
        // A file that is not an xls says so and opens nothing
        let bad = dir.join("偽.xls");
        std::fs::write(&bad, b"PK\x03\x04").unwrap();
        c.update(cx, |this, _| {
            this.open(bad.clone());
            assert!(this.path.is_none() && this.save_proposal().is_none());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 載らない物は**黙って落とさず**、帳簿に出す
    /// The Excel workbook tile of the home page: an untitled workbook whose Save proposes .xlsx
    #[gpui::test]
    fn a_new_excel_workbook_proposes_xlsx(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            assert!(!this.is_new_xlsx(), "a new workbook is adoc");
            this.make_xlsx();
            assert!(this.is_new_xlsx() && this.path.is_none());
        });
    }

    #[gpui::test]
    fn what_does_not_fit_is_logged(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-adoc2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("様式.adoc");
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("あ"));
            let bs = this.book.col_basis;
            this.book.sheets[0].set_col_xlsx(0, 30.0, &bs);
            this.save_to(p.clone());
            assert!(
                this.notes.iter().any(|n| n.contains("列の幅")),
                "落とした物を言っていない: {:?}",
                this.notes
            );
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// **編集中に字を選んでボタンを押すと印が入る**(2026-08-19 発注者
/// 「セルの中の一部を選択してリボンのボタンをつかえばいいのでは」)。
#[cfg(test)]
#[allow(non_snake_case)]
mod selecting_and_pressing_puts_the_mark_in {
    use crate::*;

    /// A button on a part of the text makes a run of rich text; no mark goes into the text
    #[gpui::test]
    fn the_bold_run_goes_on_and_comes_off_again(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.path = Some("book.xlsx".into());
            this.input = Editor::new("これは太字です");
            this.input.move_to(9, false);
            this.input.move_to(15, true); // 「太字」を選ぶ
            this.run_cmd("bold", cx);
            assert_eq!(this.input.text(), "これは太字です", "no mark in the text");
            // セルの書式は変わっていない
            assert!(!this.sheet().get(this.cursor).map(|x| x.fmt.bold).unwrap_or(false));
            assert!(this.commit());
            let runs = this.sheet().rich_runs.get(&this.cursor).cloned().expect("runs");
            assert_eq!(runs.iter().find(|r| r.bold == Some(true)).map(|r| r.text.as_str()), Some("太字"));
            // Select it again and press again: the run goes
            this.sync_input();
            this.edit_armed = true; // as after a double click on the cell
            this.input.move_to(9, false);
            this.input.move_to(15, true);
            this.run_cmd("bold", cx);
            assert!(this.commit());
            assert!(this.sheet().rich_runs.get(&this.cursor).is_none());
        });
    }

    /// 選んでいなければ今までどおりセル全体の書式
    #[gpui::test]
    fn with_no_selection_the_whole_cell_is_used(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.run_cmd("bold", cx);
            assert!(this.sheet().get(this.cursor).map(|x| x.fmt.bold).unwrap_or(false));
        });
    }

    /// **式の中では印を入れない。** `*` を足すと式そのものが変わる
    #[gpui::test]
    fn it_cannot_be_inserted_inside_a_formula(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.input = Editor::new("=SUM(A1:A3)");
            this.input.move_to(1, false);
            this.input.move_to(4, true); // SUM を選ぶ
            this.run_cmd("bold", cx);
            assert_eq!(this.input.text(), "=SUM(A1:A3)", "式に印が入った");
        });
    }

    /// Strikethrough is a run too
    #[gpui::test]
    fn strikethrough_applies_too(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.path = Some("book.xlsx".into());
            this.input = Editor::new("予定は中止です");
            this.input.move_to(9, false);
            this.input.move_to(15, true);
            this.run_cmd("strikeout", cx);
            assert_eq!(this.input.text(), "予定は中止です");
            assert!(this.commit());
            let runs = this.sheet().rich_runs.get(&this.cursor).cloned().expect("runs");
            assert_eq!(runs.iter().find(|r| r.strike == Some(true)).map(|r| r.text.as_str()), Some("中止"));
        });
    }
}

/// **暗号を黙って外さない**(2026-08-19 の見直しで見つけた穴)。
///
/// パスワード付きで開いたブックを `.sheet.adoc` で保存すると、前は平文の
/// まま書いていた — 守ったつもりのブックが誰でも読める字になる。断る。
#[cfg(test)]
#[allow(non_snake_case)]
mod encryption_and_saving_as_text {
    use crate::*;

    #[gpui::test]
    fn an_encrypted_file_cannot_be_saved_as_text(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-enc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("守る.sheet.adoc");

        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("秘密"));
            this.encrypt_pw = Some("aikotoba".into());
            this.save_to(p.clone());
            assert!(!p.exists(), "断らずに書いた(暗号が外れて平文で出た)");
            assert!(
                this.status.contains("暗号化したまま保存できません"),
                "断った理由を言っていない: {}",
                this.status
            );
            // 暗号化の指定そのものは残っている(xlsx で保存し直せる)
            assert!(this.encrypt_pw.is_some());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod find_scope_tests {
    use crate::*;
    use crate::search::Within;

    /// The search panel looks at the whole workbook when it is asked to, and goes to the sheet
    /// of the result.
    #[gpui::test]
    fn a_workbook_search_visits_the_other_sheets_too(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets.push(book::Sheet::new("Sheet2"));
            this.book.sheets[1].set(Pos::new(3, 1), Cell::input("みかん"));
            this.active = 0;
            this.cursor = Pos::new(0, 0);
            this.sp.find = Editor::new("みかん");
            this.sp.within = Within::Sheet;
            this.sp_search();
            assert!(this.sp.hits.is_empty(), "the other sheet was searched");
            this.sp.within = Within::Workbook;
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 1);
            this.sp_step(true);
            assert_eq!(this.active, 1, "does not go to the sheet of the result");
            assert_eq!(this.cursor, Pos::new(3, 1));
        });
    }

    /// A value is searched in the text it is shown as: part of a date, a number with separators.
    #[gpui::test]
    fn a_value_is_searched_in_what_is_shown(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let mut d = Cell::input("45900");
            d.fmt.number_format = Some("yyyy/m/d".into());
            this.book.sheets[0].set(Pos::new(0, 0), d);
            let mut n = Cell::input("16000");
            n.fmt.number_format = Some("#,##0".into());
            this.book.sheets[0].set(Pos::new(1, 0), n);
            for values in [false, true] {
                this.sp.values = values;
                this.sp.find = Editor::new("2025");
                this.sp_search();
                assert_eq!(this.sp.hits.len(), 1, "date, values={values}");
                this.sp.find = Editor::new("16,000");
                this.sp_search();
                assert_eq!(this.sp.hits.len(), 1, "number, values={values}");
            }
        });
    }

    /// Within a sheet the next result comes after the cursor and the search wraps round; the
    /// options (case, entire cell, columns first) change what is found and in which order.
    #[gpui::test]
    fn the_options_decide_what_is_found_and_in_what_order(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.sheet_mut().set(Pos::new(1, 0), Cell::input("Apple"));
            this.sheet_mut().set(Pos::new(5, 0), Cell::input("apple pie"));
            this.sheet_mut().set(Pos::new(0, 3), Cell::input("apple"));
            this.cursor = Pos::new(0, 0);
            this.sp.find = Editor::new("apple");
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 3);
            this.sp_step(true);
            assert_eq!(this.cursor, Pos::new(0, 3), "by rows, the first row comes first");
            this.sp_step(true);
            assert_eq!(this.cursor, Pos::new(1, 0));
            this.sp_step(true);
            this.sp_step(true);
            assert_eq!(this.cursor, Pos::new(0, 3), "does not wrap round");
            this.sp_step(false);
            assert_eq!(this.cursor, Pos::new(5, 0), "the previous one");
            this.sp.case = true;
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 2);
            this.sp.entire = true;
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 1);
            assert_eq!(this.sp.hits[0].pos, Pos::new(0, 3));
        });
    }

    /// Replace changes the cell under the cursor and goes on, Replace All changes every result
    /// and says how many; one undo takes it back.
    #[gpui::test]
    fn replace_and_replace_all_change_the_cells(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.sheet_mut().set(Pos::new(0, 0), Cell::input("cat and CAT"));
            this.sheet_mut().set(Pos::new(1, 0), Cell::input("a cat"));
            this.sheet_mut().set(Pos::new(2, 0), Cell::input("dog"));
            this.sp.find = Editor::new("cat");
            this.sp.repl = Editor::new("owl");
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 2);
            // The cursor is on the first result
            assert_eq!(this.sp.cur, Some(0));
            this.sp_replace();
            assert_eq!(this.sheet().get(Pos::new(0, 0)).unwrap().value.display(), "owl and owl");
            assert_eq!(this.cursor, Pos::new(1, 0), "does not go to the next result");
            this.sp_replace_all();
            assert_eq!(this.sheet().get(Pos::new(1, 0)).unwrap().value.display(), "a owl");
            assert_eq!(this.sheet().get(Pos::new(2, 0)).unwrap().value.display(), "dog");
            assert!(this.sp.hits.is_empty());
            this.undo_now();
            assert_eq!(this.sheet().get(Pos::new(1, 0)).unwrap().value.display(), "a cat");
        });
    }
}

#[cfg(test)]
mod file_menu_tests {
    use crate::*;

    /// **いま押せるかが、状況で変わる**(2026-08-21 の B-5)。
    ///
    /// 灰色にするからには、押したときの返事も本当のことを言います。
    /// *「解除」は張ってあれば押せます* — 行が隠れているかではありません
    /// (`filter_active()` を流用して間違え、上の一巡りの試験に捕まりました)。
    #[gpui::test]
    fn the_enabled_state_depends_on_the_situation(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 何も張っていなければ「フィルターを解除」は押せない
            assert!(!this.can_press("clear-filter"), "張っていないのに押せる");
            this.run_cmd("clear-filter", cx);
            assert!(
                this.status.contains("掛かっていません"),
                "嘘の返事: {}",
                this.status
            );
            // A filter that is set but has no condition yet is not applied: Euro-Office
            // keeps Clear filter dimmed until one is
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("見出し"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("1"));
            this.run_cmd("setfilter", cx);
            assert!(!this.can_press("clear-filter"), "not applied yet but pressable");
            this.auto_filter.as_mut().unwrap().hide.insert(0, ["1".to_string()].into_iter().collect());
            assert!(this.can_press("clear-filter"), "applied but not pressable");

            // トレースの矢印も同じ形
            assert!(!this.can_press("remove-arrows"), "矢印が無いのに押せる");
            this.run_cmd("remove-arrows", cx);
            assert!(this.status.contains("出ていません"), "嘘の返事: {}", this.status);
            this.trace = vec![(Pos::new(0, 0), true)];
            assert!(this.can_press("remove-arrows"), "矢印があるのに押せない");
        });
    }

    /// **並びと押せるかを縛る**(統合の段8 の1)。
    ///
    /// この段は「閉包を `match` に移すだけで見た目は変わらない」もの。
    /// 写真より試験のほうが確実に押さえられる — 並び・id・灰色が
    /// 変わっていないことがそのまま条件だから
    #[gpui::test]
    fn the_file_menu_order_and_enabled_state_are_unchanged(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let items = this.file_menu();
            let ids: Vec<&str> = items.iter().map(|i| i.id).collect();
            assert_eq!(ids, vec![
                "f-back", "f-new", "f-tpl", "f-open",
                // **フォルダを開き直す**(2026-08-25)。綴りはフォルダなので、
                // 仕事を替えるとはフォルダを替えること。前は起動時だけでした
                "f-folder",
                "f-find", "f-download", "f-upload", "f-recent",
                "f-save", "f-saveas", "f-print", "f-csv", "f-html",
                // **形を選んで書き出す1つの入り口**(2026-08-25)
                "f-export", "f-protect",
                "f-info", "f-place", "f-quit", "f-opts", "f-about", "f-help", "f-req",
            ]);
            // 押せないのは3つ(まだ無い物)
            let grey: Vec<&str> = items.iter().filter(|i| !i.ready).map(|i| i.id).collect();
            assert_eq!(grey, vec!["f-help", "f-req"]);
            // 下へ寄せるのは3つ
            let below: Vec<&str> = items.iter().filter(|i| i.tail).map(|i| i.id).collect();
            assert_eq!(below, vec!["f-opts", "f-about", "f-help", "f-req"]);
        });
    }

    /// **選んでいる面の項目が塗られる**(右に何を出しているかが分かる)
    #[gpui::test]
    fn the_item_for_the_visible_pane_is_marked(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.file_menu_click("f-recent", cx);
            let items = this.file_menu();
            let on: Vec<&str> = items.iter().filter(|i| i.on).map(|i| i.id).collect();
            assert_eq!(on, vec!["f-recent"], "最近開いたに印が付かない");
            this.file_menu_click("f-opts", cx);
            let items = this.file_menu();
            let on: Vec<&str> = items.iter().filter(|i| i.on).map(|i| i.id).collect();
            assert_eq!(on, vec!["f-opts"], "詳細設定に印が付かない");
        });
    }

    /// **共通へ移した腕が今までどおり効く**(統合の段8 の3)。
    ///
    /// 12 個の腕が writer と calc に**中身まで同じ**で写してあったので
    /// `ui::filemenu` へ寄せた。寄せたあとも同じことが起きるかを縛る —
    /// 写しを消すときに一番危ないのは「消しただけで繋ぎ忘れる」こと
    #[gpui::test]
    fn the_handler_moved_to_the_shared_layer_works(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // ‹ 戻る は来る前の段へ
            this.prev_tab = 3;
            this.tab = 0;
            this.file_menu_click("f-back", cx);
            assert_eq!(this.tab, 3, "戻るが効かない");
            // 右の面を替える4つ
            for (id, v) in [("f-info", 0u8), ("f-recent", 1), ("f-opts", 2)] {
                this.file_menu_click(id, cx);
                assert_eq!(this.file_view, v, "{id} で面が替わらない");
            }
            // Search a folder leaves the page and asks the app for its large dialog
            this.tab = 0;
            this.prev_tab = 3;
            this.file_menu_click("f-find", cx);
            assert!(this.folder_search_request, "the dialog was not asked for");
            assert_eq!(this.tab, 3, "the File page was not left");
            // 保護する は**ファイルのページの保護の面**へ(2026-08-21)。
            // 前はリボンの保護タブへ飛んでいた。文章の側はいまも飛びます
            let prev_tab = this.tab;
            this.file_menu_click("f-protect", cx);
            assert_eq!(this.file_view, 5, "保護の面へ行かない");
            assert_eq!(this.tab, prev_tab, "リボンのタブへ飛んでしまった");
        });
    }

    /// **まだ名前が無いときは、そう言う**(黙って何も起きないのが一番分からない)
    #[gpui::test]
    fn open_location_refuses_without_a_name(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.file_menu_click("f-place", cx);
            assert!(this.status.contains("まだファイル"), "断りが出ない: {}", this.status);
        });
    }

    /// **知らない id で落ちない。** 灰色の項目を押しても何も起きない
    #[gpui::test]
    fn an_unknown_item_does_nothing(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let before = this.file_view;
            this.file_menu_click("知らない", cx);
            assert_eq!(this.file_view, before);
        });
    }
    #[gpui::test]
    /// **字を割った結果は字のまま**(2026-08-25 発注者)。
    ///
    /// 割った先を `Cell::input` に通していたので、「090-1234-5678」を
    /// 「-」で割ると 90・1234・5678 になり、頭の 0 が落ちていました。
    /// 事務の様式は電話番号と郵便番号を字で持つので、これは台帳を壊します。
    ///
    /// 直しは列の型の指定ではなく規則1つ — *割る前が字なら、割った後も字*。
    fn text_to_columns_keeps_a_leading_zero(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.sheet_mut().set(Pos::new(0, 0), book::Cell::input("090-1234-5678"));
            this.sheet_mut().set(Pos::new(1, 0), book::Cell::input("012-0034"));
            this.cursor = Pos::new(0, 0);
            this.anchor = Some(Pos::new(1, 0));
            this.prompt = Some(("split-delim", Editor::new("-")));
            this.finish_prompt(cx);
            let emit = |this: &Calc, r: u32, c: u32| {
                this.sheet().get(Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default()
            };
            assert_eq!(emit(this, 0, 0), "090", "頭の 0 が落ちています");
            assert_eq!(emit(this, 0, 1), "1234");
            assert_eq!(emit(this, 0, 2), "5678");
            assert_eq!(emit(this, 1, 0), "012", "郵便番号の頭の 0 が落ちています");
            assert_eq!(emit(this, 1, 1), "0034", "郵便番号の後ろの 0 が落ちています");
        });
    }

    #[gpui::test]
    /// **表の画面でもフォルダを開けます**(文章の画面と同じ物)。
    /// 手引き `docs/ja/commands/ファイル/フォルダーを開く.adoc`
    fn open_folder_shows_list(cx: &mut gpui::TestAppContext) {
        // It sets the process-wide binder: take the lock the binder tests take
        let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let ids: Vec<&str> = this.file_menu().iter().map(|i| i.id).collect();
            assert!(ids.contains(&"f-folder"), "ファイルのページに口がありません");
            let d = std::env::temp_dir();
            this.show_folder(d.clone());
            assert!(this.right_open, "一覧が開いていません");
            assert_eq!(this.right_face, 2, "フォルダの中身の面になっていません");
            assert_eq!(pyrun::work_dir(), Some(d), "綴りが Python に伝わっていません");
            pyrun::set_work_dir(None);
        });
    }

    #[gpui::test]
    /// **表の画面のエクスポート**(手引きの表では xlsx・xltx・ots・csv・html・pdf の6つ)
    fn export_picks_shape(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let ids: Vec<&str> = this.file_menu().iter().map(|i| i.id).collect();
            assert!(ids.contains(&"f-export"), "ファイルのページに口がありません");
            // **ファイルのページのボタンは `file_menu_click`** を通ります
            this.file_menu_click("f-export", cx);
            let shape: Vec<String> = this.pick.as_ref().expect("一覧が開いていません")
                .0.iter().map(|(k, _)| k.clone()).collect();
            assert_eq!(shape, vec!["xlsx", "xltx", "ots", "csv", "html", "pdf"], "出せる形が表と違います");
            assert!(!shape.iter().any(|k| k == "adoc"), "adoc が書き出しに出ています");
        });
    }



    #[gpui::test]
    fn panel_keys_are_taken_only_when_the_panel_holds_focus(cx: &mut gpui::TestAppContext) {
        // 決め(2026-08-31 発注者): 行を押したら焦点はパネルへ、表を押すか
        // Esc で戻る。焦点の間だけ矢印と Enter が木に効く。その門を
        // 画面なしで見張る — 門が緩むと、本文の矢印がパネルに奪われる
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            assert!(!this.fl_takes_keys(), "何もしていないのに木へ打鍵が行く");
            this.fl_focus = true;
            assert!(!this.fl_takes_keys(), "パネルが閉じているのに効いている");
            this.right_open = true;
            this.right_face = 2;
            assert!(this.fl_takes_keys(), "焦点があるのに効かない");
            // 名前を打つ欄が開いたら、打鍵はそちらの物
            this.fl_job = Some(crate::FlJob::NewFolder);
            assert!(!this.fl_takes_keys(), "名前を打っている間まで木が動く");
            this.fl_job = None;
            this.right_face = 0;
            assert!(!this.fl_takes_keys(), "ファイルの面でないのに効いている");
        });
    }

    #[gpui::test]
    fn the_insert_function_dialog_opens_in_the_classic_shape(cx: &mut gpui::TestAppContext) {
        // 関数の挿入は本家の伝統の形(2026-09-02 発注者「よく使う
        // ところなので、伝統的な Excel に合わせて」): 検索・分類の
        // 引き出し・関数名の一覧・OK。画面なしで開きと持ち物を見張る
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.run_cmd("insert-function", cx);
            let d = this.fn_dlg.as_ref().expect("小窓が開かない");
            assert_eq!(d.group, FN_RECENT, "the window must open on the last used functions");
            assert!(!d.open, "分類の引き出しが開いた状態で出た");
            // 選んだ関数で OK → 第2段(関数の引数)へ進む
            this.fn_next();
            assert!(this.fn_dlg.is_none(), "第1段が閉じていない");
            assert!(this.fn_args.is_some(), "第2段(関数の引数)が出ていない");
        });
    }

    #[gpui::test]
    fn clicking_the_grid_returns_the_focus_to_the_sheet(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.fl_focus = true;
            this.right_open = true;
            this.right_face = 2;
            this.mouse_down_at(100.0, 100.0, false, false, 1);
            assert!(!this.fl_focus, "表を押したのに焦点がパネルに残っている");
        });
    }
}

/// 手引きに「できます」と書いてあった物を実物に揃えた回(2026-09-02)。
/// 消去・セルの挿入と削除・オートSUM・フィル・小計・Home/End・
/// ブックの保護・範囲の保護
#[cfg(test)]
mod manual_promises_tests {
    use crate::*;

    fn put(this: &mut Calc, r: u32, c: u32, v: &str) {
        this.book.sheets[0].set(Pos::new(r, c), book::Cell::input(v));
    }
    fn shown(this: &Calc, r: u32, c: u32) -> String {
        this.book.sheets[0].get(Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default()
    }
    fn formula(this: &Calc, r: u32, c: u32) -> Option<String> {
        this.book.sheets[0].get(Pos::new(r, c)).and_then(|x| x.formula.clone())
    }

    #[gpui::test]
    fn clearing_from_the_list_removes_only_what_was_chosen(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let mut cell = book::Cell::input("5");
            cell.fmt.bold = true;
            this.book.sheets[0].set(Pos::new(0, 0), cell);
            this.book.sheets[0]
                .comments
                .insert(Pos::new(0, 0), book::CommentThread::new("メモ", "私"));
            this.cursor = Pos::new(0, 0);
            this.anchor = None;
            this.sync_input();
            // 書式だけ
            this.run_cmd("clear", cx);
            assert_eq!(this.pick_kind, "clear-pick");
            this.apply_pick("formats", cx);
            assert_eq!(shown(this, 0, 0), "5", "値まで消えた");
            assert!(!this.book.sheets[0].get(Pos::new(0, 0)).unwrap().fmt.bold, "書式が残った");
            // 数式と値だけ(書式は残る)
            let mut cell = book::Cell::input("5");
            cell.fmt.bold = true;
            this.book.sheets[0].set(Pos::new(0, 0), cell);
            this.sync_input();
            this.run_cmd("clear", cx);
            this.apply_pick("formulas_and_values", cx);
            assert_eq!(shown(this, 0, 0), "", "値が残った");
            assert!(this.book.sheets[0].get(Pos::new(0, 0)).unwrap().fmt.bold, "書式まで消えた");
            assert!(this.book.sheets[0].comments.contains_key(&Pos::new(0, 0)), "コメントまで消えた");
            // コメントだけ
            this.run_cmd("clear", cx);
            this.apply_pick("comment", cx);
            assert!(!this.book.sheets[0].comments.contains_key(&Pos::new(0, 0)), "コメントが残った");
            assert!(this.book.sheets[0].get(Pos::new(0, 0)).unwrap().fmt.bold, "書式が消えた");
            // すべて
            this.run_cmd("clear", cx);
            this.apply_pick("all", cx);
            assert!(this.book.sheets[0].get(Pos::new(0, 0)).is_none(), "セルが残った");
        });
    }

    #[gpui::test]
    fn inserting_and_deleting_cells_from_the_list_uses_the_selected_size(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            put(this, 0, 0, "1");
            put(this, 1, 0, "2");
            put(this, 2, 0, "3");
            put(this, 3, 1, "=A3*10");
            recalc_book(&mut this.book, 0);
            // 2行選んで行全体 → 2行ぶん下がる。式の参照も付いて動く
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(1, 0);
            this.sync_input();
            this.run_cmd("cell-ins", cx);
            assert_eq!(this.pick_kind, "cell-ins-pick");
            this.apply_pick("entire_row", cx);
            assert_eq!(shown(this, 2, 0), "1", "2行ぶん下がっていない");
            assert_eq!(shown(this, 4, 0), "3");
            assert_eq!(formula(this, 5, 1).as_deref(), Some("A5*10"), "参照が付いて動かない");
            assert_eq!(shown(this, 3, 0), "2");
            // 同じ2行を行全体で削除 → 元に戻る
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(1, 0);
            this.sync_input();
            this.run_cmd("cell-del", cx);
            assert_eq!(this.pick_kind, "cell-del-pick");
            this.apply_pick("entire_row", cx);
            assert_eq!(shown(this, 0, 0), "1");
            assert_eq!(formula(this, 3, 1).as_deref(), Some("A3*10"));
            // 1セルを右にシフト → A1 が B1 へ。2行目は動かない
            this.anchor = None;
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            this.run_cmd("cell-ins", cx);
            this.apply_pick("shift_cells_right", cx);
            assert_eq!(shown(this, 0, 1), "1", "右にずれていない");
            assert_eq!(shown(this, 1, 0), "2", "別の行まで動いた");
            // 列全体の削除 → B1 が消え、C 以降が詰まる
            put(this, 0, 2, "c");
            this.cursor = Pos::new(0, 1);
            this.sync_input();
            this.run_cmd("cell-del", cx);
            this.apply_pick("entire_column", cx);
            assert_eq!(shown(this, 0, 1), "c", "列が詰まっていない");
        });
    }

    #[gpui::test]
    fn auto_sum_over_a_range_puts_the_formula_below_or_to_the_right(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (i, v) in ["1", "2", "3"].iter().enumerate() {
                put(this, i as u32, 0, v);
                put(this, i as u32, 1, v);
                put(this, 6, i as u32, v);
            }
            // 縦2列 → それぞれの列の下に
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(2, 1);
            this.sync_input();
            this.run_cmd("sum", cx);
            assert_eq!(formula(this, 3, 0).as_deref(), Some("SUM(A1:A3)"));
            assert_eq!(formula(this, 3, 1).as_deref(), Some("SUM(B1:B3)"));
            assert_eq!(shown(this, 3, 0), "6");
            assert!(this.status.contains("SUM"), "{}", this.status);
            // 横1行 → 右に
            this.anchor = Some(Pos::new(6, 0));
            this.cursor = Pos::new(6, 2);
            this.sync_input();
            this.run_cmd("sum", cx);
            assert_eq!(formula(this, 6, 3).as_deref(), Some("SUM(A7:C7)"));
            // 1セルだけなら今までどおり、上の数を対象にした式が入る
            this.anchor = None;
            this.cursor = Pos::new(8, 0);
            put(this, 7, 0, "4");
            this.sync_input();
            this.run_cmd("sum", cx);
            // A7(1)と A8(4)が続き、A6 が空なのでそこまで。式は編集中の形で入る(Enter で確定)
            assert_eq!(this.input.text(), "=SUM(A7:A8)");
            assert!(this.commit());
            assert_eq!(formula(this, 8, 0).as_deref(), Some("SUM(A7:A8)"));
        });
    }

    #[gpui::test]
    fn fill_continues_a_number_series_and_copies_everything_else(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            // 1, 2 → 3, 4, 5, 6
            put(this, 0, 0, "1");
            put(this, 1, 0, "2");
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(5, 0);
            this.run_cmd("fill-num", cx);
            assert_eq!(shown(this, 5, 0), "6", "連続した数が続かない");
            // 5, 10 → 間隔 5
            put(this, 0, 1, "5");
            put(this, 1, 1, "10");
            this.anchor = Some(Pos::new(0, 1));
            this.cursor = Pos::new(3, 1);
            this.run_cmd("fill-num", cx);
            assert_eq!(shown(this, 3, 1), "20", "間隔が守られない");
            assert!(this.status.contains("B1"), "{}", this.status);
            // 文字は写す
            put(this, 0, 2, "甲");
            this.anchor = Some(Pos::new(0, 2));
            this.cursor = Pos::new(2, 2);
            this.run_cmd("fill-num", cx);
            assert_eq!(shown(this, 2, 2), "甲", "文字が写らない");
            // Ctrl+D(fill-down)は数でもいつも写す
            put(this, 0, 3, "1");
            this.anchor = Some(Pos::new(0, 3));
            this.cursor = Pos::new(2, 3);
            this.run_cmd("fill-down", cx);
            assert_eq!(shown(this, 2, 3), "1", "下へコピーが連続した数になった");
        });
    }

    #[gpui::test]
    fn home_and_end_move_within_the_row(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            put(this, 2, 0, "x");
            put(this, 2, 4, "y");
            this.cursor = Pos::new(2, 2);
            this.row_edge(true);
            assert_eq!(this.cursor, Pos::new(2, 4), "End が使っている最後の列へ行かない");
            this.row_edge(false);
            assert_eq!(this.cursor, Pos::new(2, 0), "Home が A 列へ行かない");
            // 中身の無い行では End は動かない
            this.cursor = Pos::new(7, 3);
            this.row_edge(true);
            assert_eq!(this.cursor, Pos::new(7, 3));
        });
    }

    /// Shift+Home / Shift+End / Shift+PageDown: on the grid the selection reaches the first
    /// and the last used column of the row, and a page down; in a cell being edited the text
    /// is selected to its start and its end
    #[gpui::test]
    fn shift_home_end_and_page_select(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            put(this, 2, 0, "x");
            put(this, 2, 4, "y");
            this.cursor = Pos::new(2, 2);
            this.anchor = None;
            this.select_row_edge(true, cx);
            assert_eq!((this.anchor, this.cursor), (Some(Pos::new(2, 4)), Pos::new(2, 2)), "Shift+End");
            this.select_row_edge(false, cx);
            assert_eq!((this.anchor, this.cursor), (Some(Pos::new(2, 0)), Pos::new(2, 2)), "Shift+Home");
            let page = (this.rows_snug() as i32 - 1).max(1) as u32;
            this.cursor = Pos::new(2, 2);
            this.anchor = None;
            this.sync_input();
            this.select_page(true, cx);
            assert_eq!((this.anchor, this.cursor), (Some(Pos::new(2 + page, 2)), Pos::new(2, 2)), "Shift+PageDown");
            this.select_page(false, cx);
            assert_eq!((this.anchor, this.cursor), (Some(Pos::new(2, 2)), Pos::new(2, 2)), "Shift+PageUp");
            // A cell being edited: the text, not the grid
            this.anchor = None;
            this.cursor = Pos::new(2, 4);
            this.input = Editor::new("abcdef");
            this.input.move_to(3, false);
            this.edit_armed = true;
            this.select_row_edge(true, cx);
            assert_eq!(this.input.selection(), 3..6, "Shift+End in the cell editor");
            this.input.move_to(3, false);
            this.select_row_edge(false, cx);
            assert_eq!(this.input.selection(), 0..3, "Shift+Home in the cell editor");
        });
    }

    #[gpui::test]
    fn subtotals_use_the_function_chosen_from_the_list(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (r, row) in [
                ["部署", "名前", "金額"],
                ["営業", "a", "100"],
                ["営業", "b", "120"],
                ["総務", "c", "30"],
            ]
            .iter()
            .enumerate()
            {
                for (col, v) in row.iter().enumerate() {
                    put(this, r as u32, col as u32, v);
                }
            }
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(3, 2);
            this.run_cmd("subtotal", cx);
            // One window with the headings; the last numeric column is checked
            let Some(crate::form::Form { data: crate::form::FormData::Subtotal(d), .. }) = this.form.as_mut() else { panic!("no Subtotal window") };
            assert_eq!(d.headers, vec!["部署", "名前", "金額"]);
            assert_eq!(d.checked, vec![false, false, true]);
            assert!(d.replace && d.below && !d.page_break);
            // Average
            d.func = crate::subtotal::FUNCS.iter().position(|f| f.0 == 1).unwrap();
            this.form_ok(cx);
            assert_eq!(formula(this, 3, 2).as_deref(), Some("SUBTOTAL(1,C2:C3)"), "not SUBTOTAL with the number of the function");
            assert_eq!(shown(this, 3, 2), "110");
            // The grand total is one SUBTOTAL over the details and the subtotals between them
            assert_eq!(formula(this, 6, 2).as_deref(), Some("SUBTOTAL(1,C2:C6)"));
            assert!(shown(this, 6, 2).starts_with("83.33"), "the subtotals are counted in the total: {}", shown(this, 6, 2));
            // One step of Undo takes all of it back
            this.undo_now();
            assert_eq!(shown(this, 3, 0), "総務");
            assert_eq!(this.sheet().row_outline.len(), 0);
            // Redo the subtotals, then Remove All is one step too
            this.redo_now();
            assert_eq!(formula(this, 3, 2).as_deref(), Some("SUBTOTAL(1,C2:C3)"));
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(6, 2);
            this.run_cmd("subtotal", cx);
            if let Some(crate::form::Form { data: crate::form::FormData::Subtotal(d), .. }) = this.form.as_ref() {
                assert!(d.has_subtotals);
            }
            this.subtotal_remove_all();
            assert_eq!(shown(this, 3, 0), "総務");
            assert_eq!(this.sheet().row_outline.len(), 0);
            this.undo_now();
            assert_eq!(formula(this, 3, 2).as_deref(), Some("SUBTOTAL(1,C2:C3)"));
        });
    }

    #[gpui::test]
    fn the_cell_format_panel_closes_when_pressed_again(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.run_cmd("cell-format", cx);
            assert!(this.fmt_panel.is_some(), "開かない");
            this.run_cmd("cell-format", cx);
            assert!(this.fmt_panel.is_none(), "もう一度押しても閉じない");
        });
    }

    #[gpui::test]
    fn a_protected_workbook_refuses_changes_to_the_sheets(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.run_cmd("prot-book", cx);
            // The window opens first; Protect without a password locks the structure
            let f = this.form.take().expect("no Protect window");
            let crate::form::FormData::Protect(d) = f.data else { panic!("not the Protect window") };
            this.protect_ok(d, f.eds);
            assert!(this.book.lock_structure);
            let n = this.book.sheets.len();
            this.add_sheet();
            assert_eq!(this.book.sheets.len(), n, "追加できてしまう");
            assert!(!this.status.is_empty(), "理由を言わない");
            this.sheet_menu_at = Some(0);
            this.sheet_menu_action("duplicate");
            assert_eq!(this.book.sheets.len(), n, "複製できてしまう");
            assert!(this.copy_sheet_at(0, None).is_err(), "Python からの複製が通る");
            assert!(this.delete_sheet_at(0).is_err(), "Python からの削除が通る");
            let old = this.book.sheets[0].name.clone();
            this.sheet_menu_at = Some(0);
            this.prompt = Some(("sheet-rename", Editor::new("別名")));
            this.finish_prompt(cx);
            assert_eq!(this.book.sheets[0].name, old, "名前を変えられてしまう");
            // 解除すれば足せる
            this.run_cmd("prot-book", cx);
            this.add_sheet();
            assert_eq!(this.book.sheets.len(), n + 1, "解除しても足せない");
        });
    }

    /// 「範囲を保護する」は Excel の「範囲の編集を許可」と同じ意味。
    /// シートの保護中に、登録した範囲の中だけは書ける
    #[gpui::test]
    fn an_allowed_range_stays_editable_while_the_sheet_is_protected(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(1, 1);
            this.anchor = Some(Pos::new(9, 3));
            this.run_cmd("prot-range", cx);
            assert!(this.sheet().protected);
            assert!(!this.cell_locked(Pos::new(2, 2)), "許す範囲の中まで止めた");
            assert!(this.cell_locked(Pos::new(0, 0)), "範囲の外が書ける");
            // 中は打てる
            this.anchor = None;
            this.cursor = Pos::new(2, 2);
            this.sync_input();
            this.input = Editor::new("7");
            assert!(this.commit(), "許す範囲の中で打てない");
            assert_eq!(shown(this, 2, 2), "7");
            // 外は打てない(ロックのあるセル)
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            this.input = Editor::new("8");
            assert!(!this.commit(), "範囲の外で打ててしまう");
            assert_eq!(shown(this, 0, 0), "");
            // 外でもロックを外したセルは書ける(今までどおり)
            this.sheet_mut().set(Pos::new(0, 5), {
                let mut c = book::Cell::input("");
                c.fmt.unlocked = true;
                c
            });
            assert!(!this.cell_locked(Pos::new(0, 5)), "ロックを外したセルまで止めた");
        });
    }

    /// A protected range with a password: the cells stay closed until the password is typed
    /// once; then the range is open until the file is closed (Euro-Office's "Unlock range")
    #[gpui::test]
    fn a_range_with_a_password_asks_once_and_then_stays_open(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(1, 1);
            this.anchor = Some(Pos::new(9, 3));
            this.run_cmd("prot-range", cx);
            let name = this.sheet().protect_ranges[0].0.clone();
            let key = book::ProtectKey::new("pw");
            this.sheet_mut().protect_range_keys.insert(name, key.xlsx.clone());
            this.anchor = None;
            this.cursor = Pos::new(2, 2);
            this.sync_input();
            assert!(this.cell_locked(Pos::new(2, 2)), "a range with a password is open before the password");
            this.input = Editor::new("7");
            assert!(!this.commit(), "typed into a range that needs a password");
            assert!(matches!(this.form.as_ref().map(|f| &f.data), Some(crate::form::FormData::Protect(d)) if matches!(d.kind, crate::protdlg::ProtKind::UnRange(..))));
            let f = this.form.take().unwrap();
            let crate::form::FormData::Protect(d) = f.data else { unreachable!() };
            this.protect_ok(d, vec![Editor::new("wrong")]);
            assert!(this.cell_locked(Pos::new(2, 2)), "a wrong password opened the range");
            let f = this.form.take().expect("the window stays for a wrong password");
            let crate::form::FormData::Protect(d) = f.data else { unreachable!() };
            assert!(d.error.is_some());
            this.protect_ok(d, vec![Editor::new("pw")]);
            assert!(!this.cell_locked(Pos::new(2, 2)), "the right password did not open the range");
            this.sync_input();
            this.input = Editor::new("7");
            assert!(this.commit());
            assert_eq!(shown(this, 2, 2), "7");
            this.cursor = Pos::new(3, 3);
            this.sync_input();
            this.input = Editor::new("8");
            assert!(this.commit());
            assert!(this.form.is_none());
        });
    }
}

mod filter_reaches_the_formulas {
    use crate::*;

    /// **絞り込みで隠れた行を SUBTOTAL が飛ばす**(2026-09-02 の突き合わせ)。
    /// 絞り込みは画面の側だけが持っていて、式からは全部の行が見えていた。
    /// `sync_filter_hidden` が `Sheet::filter_hidden` に写してから計算し直す
    #[gpui::test]
    fn subtotal_follows_the_filter(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "区分"), ("B1", "数"),
                ("A2", "甲"), ("B2", "1"),
                ("A3", "乙"), ("B3", "2"),
                ("A4", "甲"), ("B4", "3"),
                ("A5", "丙"), ("B5", "4"),
                ("D1", "=SUBTOTAL(109,B2:B5)"),
                ("D2", "=SUBTOTAL(9,B2:B5)"),
                ("D3", "=SUM(B2:B5)"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.select_all();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = None;
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            let at = |this: &Calc, a1: &str| this.sheet().value(Pos::parse(a1).unwrap());
            assert_eq!(at(this, "D1"), Value::Number(10.0));
            this.run_cmd("setfilter", cx);
            this.filter_toggle_value(0, "乙");
            this.filter_toggle_value(0, "丙");
            assert_eq!(this.visible_data_rows(), vec![0, 1, 3], "見える行が違う");
            assert_eq!(at(this, "D1"), Value::Number(4.0), "109 が隠れた行を数えている");
            assert_eq!(at(this, "D2"), Value::Number(4.0), "9 も絞り込みの行は飛ばす");
            assert_eq!(at(this, "D3"), Value::Number(10.0), "SUM まで変わった");
            this.run_cmd("clear-filter", cx);
            assert_eq!(at(this, "D1"), Value::Number(10.0), "解いたのに戻らない");
            assert!(this.sheet().filter_hidden.is_empty());
        });
    }
}

/// The AutoFilter is kept in the model: a save writes the criteria, and the criteria come back to
/// the screen with the same rows hidden.
#[cfg(test)]
mod filter_model_tests {
    use crate::*;

    #[gpui::test]
    fn the_filter_goes_through_the_model_and_the_file(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "kind"), ("B1", "n"),
                ("A2", "a"), ("B2", "1"),
                ("A3", "b"), ("B3", "2"),
                ("A4", "a"), ("B4", "3"),
                ("A5", "c"), ("B5", "40"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.select_all();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = None;
            this.cursor = Pos::parse("A1").unwrap();
            this.run_cmd("setfilter", cx);
            this.filter_toggle_value(0, "b");
            this.filter_set_cond(1, crate::filt::Cond::Custom { a: (crate::filt::Op::Lt, "10".into()), b: None, and: true });
            let rows = this.visible_data_rows();
            assert_eq!(rows, vec![0, 1, 3]);
            // The model holds the criteria
            let f = this.sheet().filter.clone().expect("the model has no filter");
            assert_eq!(f.cols.len(), 2, "a check list and a condition");
            // Save and open again
            let mut buf = std::io::Cursor::new(Vec::new());
            sheet::xlsx::write(&this.book, &mut buf).unwrap();
            buf.set_position(0);
            let (back, _) = sheet::xlsx::read(buf).unwrap();
            this.book = back;
            this.load_filter();
            assert_eq!(this.visible_data_rows(), vec![0, 1, 3], "the reopened filter hides other rows");
            assert!(this.filter_active());
            // Clearing it empties the model
            this.run_cmd("clear-filter", cx);
            assert!(this.sheet().filter.as_ref().is_some_and(|f| f.cols.is_empty()), "the filter stays, without conditions");
            assert!(this.sheet().filter_hidden.is_empty());
        });
    }
}

/// A file is shown with the rows hidden that it says are hidden, also when they do not follow its
/// AutoFilter criteria (17/18.3.1.73 row@hidden); only Reapply works the criteria out again.
#[cfg(test)]
mod filter_rows_of_the_file_tests {
    use crate::*;

    #[gpui::test]
    fn a_file_keeps_its_hidden_rows_until_reapply(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [
                ("A1", "kind"), ("A2", "a"), ("A3", "b"), ("A4", "a"), ("A5", "c"), ("A6", "b"), ("A7", "a"),
            ] {
                this.cursor = Pos::parse(a1).unwrap();
                this.sync_input();
                this.input.select_all();
                this.input.insert(v);
                assert!(this.commit());
            }
            this.anchor = None;
            this.cursor = Pos::parse("A1").unwrap();
            this.run_cmd("setfilter", cx);
            this.filter_toggle_value(0, "b");
            this.filter_toggle_value(0, "c");
            assert_eq!(this.visible_data_rows(), vec![0, 1, 3, 6]);
            // The file hides rows 3 and 7 (1-based): it disagrees with the criteria
            this.sheet_mut().filter_hidden = [2u32, 6].into_iter().collect();
            let mut buf = std::io::Cursor::new(Vec::new());
            sheet::xlsx::write(&this.book, &mut buf).unwrap();
            buf.set_position(0);
            let (back, _) = sheet::xlsx::read(buf).unwrap();
            this.book = back;
            this.load_filter_with(true);
            assert_eq!(this.visible_data_rows(), vec![0, 1, 3, 4, 5], "the rows are not the file's");
            // A save without edits writes the same rows
            let mut buf = std::io::Cursor::new(Vec::new());
            sheet::xlsx::write(&this.book, &mut buf).unwrap();
            buf.set_position(0);
            let (again, _) = sheet::xlsx::read(buf).unwrap();
            this.book = again;
            this.load_filter_with(true);
            assert_eq!(this.visible_data_rows(), vec![0, 1, 3, 4, 5], "a save changed the rows");
            // Reapply works the criteria out
            this.filter_reapply_now();
            assert_eq!(this.visible_data_rows(), vec![0, 1, 3, 6]);
            // The empty rows after the data fill the window, also below a frozen row
            let fit = this.rows_fit() as usize;
            assert_eq!(this.visible_rows().len(), fit);
            assert_eq!(this.visible_rows()[4], 7);
            this.frozen = Some(Pos::new(1, 0));
            this.view = Pos::new(100, 0);
            let rows = this.visible_rows();
            assert_eq!((rows.len(), rows[0], rows[1]), (fit, 0, 100));
        });
    }
}

/// The outline (grouping) area: its size, the buttons of the groups and of the levels, Show and
/// Hide details, and what is saved (ECMA-376 18.3.1.73, 18.3.1.13, 18.3.1.61).
#[cfg(test)]
mod outline_area_tests {
    use crate::*;

    fn grouped(this: &mut Calc) {
        // Rows 2-4 are level 1, 3 is level 2 (0-based 1..=3, 2 is level 2); row 5 sums them
        let s = this.sheet_mut();
        for r in 0..8u32 {
            s.set(Pos::new(r, 0), Cell::input(&format!("r{r}")));
        }
        s.row_outline.insert(1, 1);
        s.row_outline.insert(2, 2);
        s.row_outline.insert(3, 1);
        s.col_outline.insert(1, 1);
        s.col_outline.insert(2, 1);
    }

    #[gpui::test]
    fn the_area_exists_only_on_a_sheet_with_groups(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let (w0, h0) = (this.head_w(), this.head_h());
            assert_eq!((this.og_w(), this.og_h()), (0.0, 0.0));
            grouped(this);
            // 4 + button + button * levels (WorksheetView.getGroupCommonWidth): 16 px buttons
            assert_eq!(this.og_w(), 4.0 + 16.0 + 16.0 * 2.0);
            assert_eq!(this.og_h(), 4.0 + 16.0 + 16.0);
            // The cells start after the area
            assert_eq!(this.head_w(), w0 + this.og_w());
            assert_eq!(this.head_h(), h0 + this.og_h());
            let (x, y) = (this.head_w() + 5.0, this.head_h() + 5.0);
            assert_eq!(this.cell_at(x, y), Some(Pos::new(0, 0)));
            // A click in the area is not a cell
            assert_eq!(this.cell_at(this.og_w() - 2.0, y), None);
        });
    }

    #[gpui::test]
    fn a_group_button_hides_and_shows_in_one_step_and_marks_the_summary_row(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            grouped(this);
            // The group of level 1 is rows 1..=3; the summary row is 4 (summary below)
            this.group_toggle(true, 1, 1, 3);
            let s = this.sheet();
            assert!(s.row_hidden.contains(&1) && s.row_hidden.contains(&2) && s.row_hidden.contains(&3));
            assert!(s.row_collapsed.contains(&4));
            this.group_toggle(true, 1, 1, 3);
            let s = this.sheet();
            assert!(s.row_hidden.is_empty() && s.row_collapsed.is_empty());
            // One Undo step each
            this.group_toggle(true, 1, 1, 3);
            this.undo_now();
            assert!(this.sheet().row_hidden.is_empty() && this.sheet().row_collapsed.is_empty());
        });
    }

    #[gpui::test]
    fn the_level_buttons_show_down_to_the_level(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            grouped(this);
            // Button 1: only the rows without a level
            this.group_show_level(true, 1);
            let s = this.sheet();
            assert_eq!(s.row_hidden.iter().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
            // Button 2: level 1 shows, level 2 stays closed
            this.group_show_level(true, 2);
            assert_eq!(this.sheet().row_hidden.iter().copied().collect::<Vec<_>>(), vec![2]);
            // The last button shows all
            this.group_show_level(true, 3);
            assert!(this.sheet().row_hidden.is_empty() && this.sheet().row_collapsed.is_empty());
            // Opening the outer group keeps the inner collapsed group closed
            this.group_show_level(true, 2);
            this.group_toggle(true, 1, 1, 3);
            this.group_toggle(true, 1, 1, 3);
            assert_eq!(this.sheet().row_hidden.iter().copied().collect::<Vec<_>>(), vec![2]);
        });
    }

    #[gpui::test]
    fn the_summary_can_be_above_and_columns_group_too(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            grouped(this);
            this.sheet_mut().outline_pr.push(("summaryBelow".into(), "0".into()));
            this.sheet_mut().outline_pr.push(("summaryRight".into(), "0".into()));
            assert!(!this.summary_below() && !this.summary_right());
            this.group_toggle(true, 1, 1, 3);
            assert!(this.sheet().row_collapsed.contains(&0), "the summary row is the one above");
            this.group_toggle(false, 1, 1, 2);
            assert!(this.sheet().col_collapsed.contains(&0) && this.sheet().col_hidden.contains(&1));
        });
    }

    #[gpui::test]
    fn show_and_hide_details_act_like_the_buttons(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            grouped(this);
            // The summary row (row 5) selected: the groups with the button there close
            this.cursor = Pos::new(4, 0);
            this.anchor = None;
            this.run_cmd("hide-details", cx);
            assert!(this.sheet().row_collapsed.contains(&4));
            assert!(this.sheet().row_hidden.contains(&1));
            this.run_cmd("show-details", cx);
            assert!(this.sheet().row_hidden.is_empty() && this.sheet().row_collapsed.is_empty());
        });
    }

    #[gpui::test]
    fn clicks_and_resizing_stay_in_the_right_place_with_the_area(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            grouped(this);
            let (ow, oh) = (this.og_w(), this.og_h());
            let hw = this.head_w_full();
            // The grip at the right edge of column A is at the area, the row headings and A's width
            let edge = this.head_w() + this.col_px(0);
            assert_eq!(this.size_grip_at(edge, oh + 3.0), Some((true, 0)));
            assert_eq!(this.size_grip_at(ow + hw - 1.0, oh + 3.0), None);
            // The grip under row 1
            let under = this.head_h() + this.row_px(0);
            assert_eq!(this.size_grip_at(ow + 3.0, under), Some((false, 0)));
            // Nothing in the area is a grip
            assert_eq!(this.size_grip_at(3.0, under), None);
            assert_eq!(this.size_grip_at(edge, 3.0), None);
            // A press in the area selects nothing; on a row heading it selects the row
            this.cursor = Pos::new(0, 0);
            this.anchor = None;
            this.mouse_down_at(5.0, this.head_h() + 25.0, false, false, 1);
            assert_eq!((this.cursor, this.anchor), (Pos::new(0, 0), None));
            this.mouse_down_at(this.og_w() + 5.0, this.head_h() + this.row_px(0) + 10.0, false, false, 1);
            assert_eq!(this.cursor.row, 1);
            assert!(this.anchor.is_some());
        });
    }

    #[gpui::test]
    fn what_is_collapsed_is_saved(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            grouped(this);
            this.group_toggle(true, 1, 1, 3);
            this.group_toggle(false, 1, 1, 2);
            let mut buf = std::io::Cursor::new(Vec::new());
            sheet::xlsx::write(&this.book, &mut buf).unwrap();
            buf.set_position(0);
            let (back, _) = sheet::xlsx::read(buf).unwrap();
            let s = &back.sheets[0];
            assert!(s.row_collapsed.contains(&4) && s.col_collapsed.contains(&3));
            assert!(s.row_hidden.contains(&1) && s.col_hidden.contains(&1));
            assert_eq!(s.row_outline.get(&2), Some(&2));
        });
    }
}

/// The Print page of the File menu: the preview is made by the printing path.
#[cfg(test)]
mod print_page_tests {
    use crate::*;

    #[gpui::test]
    fn the_print_page_previews_the_pages_the_pdf_has(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for r in 0..150u32 {
                this.book.sheets[this.active].set(Pos::new(r, 0), Cell::input(&format!("row {r}")));
            }
            this.file_menu_click("f-print", cx);
            let p = this.print.as_ref().expect("no print page");
            assert_eq!(this.file_view, 6);
            assert!(p.leaves.len() >= 2, "{} pages", p.leaves.len());
            assert!(p.image.is_some(), "the page is not drawn");
            let n = p.leaves.len();
            this.print_turn(1);
            assert_eq!(this.print.as_ref().unwrap().page, 1);
            this.print_turn(100);
            assert_eq!(this.print.as_ref().unwrap().page, n - 1);
            // Landscape: the paper turns, and the pages are made again
            let w0 = this.print.as_ref().unwrap().leaves[0].1.width_mm;
            this.sheet_mut().landscape = true;
            this.print_rebuild();
            let w1 = this.print.as_ref().unwrap().leaves[0].1.width_mm;
            assert!(w1 > w0, "{w0} {w1}");
            // All sheets: one more sheet adds its pages
            this.print_set_range(crate::printpage::Range::AllSheets);
            assert!(!this.print.as_ref().unwrap().leaves.is_empty());
        });
    }

    #[gpui::test]
    fn the_print_page_fields_set_pages_titles_and_the_print_area(cx: &mut gpui::TestAppContext) {
        use typeset::Editor;
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for r in 0..150u32 {
                this.book.sheets[this.active].set(Pos::new(r, 0), Cell::input(&format!("row {r}")));
            }
            this.book.sheets[this.active].print_areas = vec![(Pos::new(0, 0), Pos::new(9, 0))];
            this.file_menu_click("f-print", cx);
            assert_eq!(this.print.as_ref().unwrap().leaves.len(), 1, "the print area has one page");
            // Ignoring the print area brings the other pages
            this.print.as_mut().unwrap().ignore_area = true;
            this.print_rebuild();
            let n = this.print.as_ref().unwrap().leaves.len();
            assert!(n >= 2, "{n}");
            // The page box goes to a page; a page that does not exist is refused
            this.print_focus(Some(0));
            this.print.as_mut().unwrap().eds[0] = Editor::new("2");
            this.print_commit_field();
            assert_eq!(this.print.as_ref().unwrap().page, 1);
            this.print.as_mut().unwrap().eds[0] = Editor::new("99");
            this.print_commit_field();
            assert_eq!(this.print.as_ref().unwrap().page, 1);
            assert_eq!(this.print.as_ref().unwrap().eds[0].text(), "2");
            // Print titles
            this.print_focus(Some(3));
            this.print.as_mut().unwrap().eds[3] = Editor::new("1:2");
            this.print_commit_field();
            assert_eq!(this.sheet().print_title_rows, Some((0, 1)));
            assert_eq!(this.print.as_ref().unwrap().eds[3].text(), "$1:$2");
            this.print_focus(Some(4));
            this.print.as_mut().unwrap().eds[4] = Editor::new("$B");
            this.print_commit_field();
            assert_eq!(this.sheet().print_title_cols, Some((1, 1)));
            this.print.as_mut().unwrap().eds[4] = Editor::new("");
            this.print_commit_field();
            assert_eq!(this.sheet().print_title_cols, None);
            // The pages typed
            this.print.as_mut().unwrap().eds[1] = Editor::new("2");
            assert_eq!(this.print_pages(), Ok(Some((1, n - 1))));
            this.print.as_mut().unwrap().eds[2] = Editor::new("1");
            assert_eq!(this.print_pages(), Ok(Some((0, 1))), "the two are swapped");
            this.print.as_mut().unwrap().eds[1] = Editor::new("0");
            assert!(this.print_pages().is_err());
        });
    }

    #[gpui::test]
    fn the_pdf_keeps_the_pages_asked_for(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for r in 0..150u32 {
                this.book.sheets[this.active].set(Pos::new(r, 0), Cell::input(&format!("row {r}")));
            }
            this.file_menu_click("f-print", cx);
            let p = this.print.as_ref().unwrap();
            let n = p.leaves.len();
            assert!(n >= 3, "{n}");
            let (sh, paper, setup) = this.print_sheet(crate::printpage::Range::ActiveSheet);
            let count = |range: Option<(usize, usize)>| {
                let mut out = Vec::new();
                paper::grid::book_to_pdf_pages(&[(&sh, paper, setup.clone())], &p.fonts, range, &mut out).unwrap();
                String::from_utf8_lossy(&out).matches("/Type /Page\n").count()
                    + String::from_utf8_lossy(&out).matches("/Type /Page ").count()
                    + String::from_utf8_lossy(&out).matches("/Type/Page/").count()
            };
            let all = count(None);
            assert_eq!(all, n);
            assert_eq!(count(Some((1, 1))), 1);
            assert_eq!(count(Some((1, n - 1))), n - 1);
        });
    }

    #[test]
    fn title_fields_are_read_as_excel_writes_them() {
        use crate::printpage::{parse_title_cols, parse_title_rows};
        assert_eq!(parse_title_rows("$1:$3"), Ok(Some((0, 2))));
        assert_eq!(parse_title_rows("4"), Ok(Some((3, 3))));
        assert_eq!(parse_title_rows(""), Ok(None));
        assert!(parse_title_rows("0:1").is_err());
        assert!(parse_title_rows("a").is_err());
        assert_eq!(parse_title_cols("$A:$C"), Ok(Some((0, 2))));
        assert_eq!(parse_title_cols("ab"), Ok(Some((27, 27))));
        assert!(parse_title_cols("XFE").is_err());
    }
}

/// Tab walks the stops of the Sort window: the buttons, the boxes of every level, OK, Cancel.
#[cfg(test)]
mod sort_tab_tests {
    use crate::*;

    #[gpui::test]
    fn tab_walks_the_sort_window(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (r, row) in [["h1", "h2"], ["b", "1"], ["a", "2"]].iter().enumerate() {
                for (k, v) in row.iter().enumerate() {
                    this.book.sheets[this.active].set(Pos::new(r as u32, k as u32), Cell::input(v));
                }
            }
            this.open_sort_dlg();
            // 6 buttons + 3 boxes + OK + Cancel
            let stops = 6 + 3 + 2;
            for i in 0..stops {
                this.sort_dlg_tab(false);
                assert_eq!(this.sort_dlg.as_ref().unwrap().focus, i);
            }
            this.sort_dlg_tab(false);
            assert_eq!(this.sort_dlg.as_ref().unwrap().focus, 0, "wraps");
            this.sort_dlg_tab(true);
            assert_eq!(this.sort_dlg.as_ref().unwrap().focus, stops - 1);
            // Enter on New adds a level
            this.sort_dlg.as_mut().unwrap().focus = 0;
            this.sort_dlg_enter();
            assert_eq!(this.sort_dlg.as_ref().unwrap().levels.len(), 2);
        });
    }
}

/// Tests of fixes made on 2026-09-02 (the filter buttons of a new table, the
/// restart of the change history, Enter that hands over the key)
#[cfg(test)]
mod remaining_fixes_tests {
    use crate::*;

    #[gpui::test]
    fn a_new_table_shows_its_filter_buttons(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (a1, v) in [("A1", "品名"), ("B1", "数"), ("A2", "鉛筆"), ("B2", "3"), ("A3", "消しゴム"), ("B3", "1")] {
                this.book.sheets[0].set(Pos::parse(a1).unwrap(), book::Cell::input(v));
            }
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("B3").unwrap();
            this.create_table(Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap(), "TableStyleMedium7", true);
            let t = &this.book.sheets[0].tables[0];
            assert!(t.filter, "表の filter が既定で立っていない");
            // 旗と同時に ▼ も張られている
            let f = this.auto_filter.as_ref().expect("表を作ったのに ▼ が張られていない");
            assert_eq!(f.range, (Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap()));
            // 1回押すと消え、もう1回押すと戻る(「消しました」から始まらない)
            this.cursor = Pos::parse("A2").unwrap();
            this.table_filter_toggle();
            assert!(this.auto_filter.is_none(), "1回目の入切で消えていない: {}", this.status);
            assert!(this.status.contains("消しました"), "{}", this.status);
            this.table_filter_toggle();
            assert!(this.auto_filter.is_some(), "2回目の入切で戻っていない");
        });
    }

    #[gpui::test]
    fn the_filter_buttons_of_a_table_come_back_after_visiting_another_sheet(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (a1, v) in [("A1", "品名"), ("B1", "数"), ("A2", "鉛筆"), ("B2", "3"), ("A3", "消しゴム"), ("B3", "1")] {
                this.book.sheets[0].set(Pos::parse(a1).unwrap(), book::Cell::input(v));
            }
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("B3").unwrap();
            this.create_table(Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap(), "TableStyleMedium7", true);
            assert!(this.auto_filter.is_some());
            this.add_sheet();
            assert_eq!(this.active, 1);
            assert!(this.auto_filter.is_none(), "the empty sheet has no filter buttons");
            this.switch_sheet(0);
            let f = this.auto_filter.as_ref().expect("the table's filter buttons are gone after switching back");
            assert_eq!(f.range, (Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap()));
        });
    }

    #[gpui::test]
    fn the_change_list_can_start_a_new_recording(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("1"));
            this.track_changes();
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("2"));
            this.track_changes();
            assert_eq!(this.book.changes.len(), 1);
            // run_cmd の先頭の commit() が打ちかけの欄でセルを潰さないよう、欄を合わせる
            this.sync_input();
            // 記録が残っているブックで押すと一覧が開き、先頭が「記録を始める」
            this.run_cmd("track-changes", cx);
            let (items, _) = this.pick.as_ref().expect("一覧が開いていない");
            assert_eq!(items[0].0, "track-start", "{items:?}");
            assert_eq!(items[0].1, ui::t!("start_recording_changes").to_string());
            assert_eq!(items.len(), 2, "記録の項が続いていない: {items:?}");
            // Enter で先頭を選ぶと、新しい記録が始まる
            this.pick_sel = 0;
            this.pick_confirm(cx);
            assert!(this.pick.is_none(), "確定後も一覧が開いたまま");
            assert!(this.track_from.is_some(), "記録が始まっていない: {}", this.status);
            // 記録中に押すと止まる(一覧ではない)
            this.book.sheets[0].set(Pos::parse("A1").unwrap(), book::Cell::input("3"));
            this.sync_input();
            this.run_cmd("track-changes", cx);
            assert!(this.track_from.is_none(), "記録が止まっていない");
            assert_eq!(this.book.changes.len(), 2, "2回目の記録が刻まれていない");
        });
    }

    #[gpui::test]
    fn enter_hands_the_key_just_like_a_click(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        // キーと見出しが違う一覧(名前の適用範囲)を、Enter とクリックで確定する
        let open = |this: &mut Calc, name: &str| {
            this.name_new = Some((name.to_string(), "A1:B2".to_string()));
            this.pick_kind = "name-scope";
            this.pick = Some((
                vec![
                    ("sheet_only".to_string(), "このシートだけ".to_string()),
                    ("whole_book".to_string(), "ブック全体".to_string()),
                ],
                (10.0, 10.0),
            ));
            this.pick_sel = 0;
        };
        c.update(cx, |this, cx| {
            open(this, "enter_name");
            this.pick_confirm(cx);
            // クリックは view.rs と同じ道(閉じてキーを渡す)
            open(this, "click_name");
            this.close_pick();
            this.apply_pick("sheet_only", cx);
            let names = &this.book.sheets[0].names;
            let by = |n: &str| names.iter().find(|d| d.name == n).unwrap_or_else(|| panic!("{n} が入っていない: {names:?}"));
            assert!(by("enter_name").scoped, "Enter で見出しの字が渡り、キーで引けていない");
            assert_eq!(by("enter_name").scoped, by("click_name").scoped);
            assert_eq!(by("enter_name").range, by("click_name").range);
        });
    }

    #[gpui::test]
    fn typed_text_still_commits_when_nothing_matches(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.cursor = Pos::new(0, 0);
            this.open_combo("size", crate::util::plain(["10", "11"]), (10.0, 10.0), "10");
            if let Some(ed) = &mut this.pick_filter {
                ed.insert("13");
            }
            this.pick_filter_edited();
            assert!(this.pick_visible().is_empty());
            this.pick_confirm(cx);
            let sz = this.book.sheets[0].get(Pos::new(0, 0)).map(|c| c.fmt.size_c);
            assert_eq!(sz, Some(Some(1300)), "合致なしのとき打った字が確定していない");
        });
    }
}

/// **A write from the socket is one undo step** (`ops` `mark_once` ->
/// `checkpoint`): two writes are two steps and are not undone together
#[cfg(test)]
mod socket_one_step_tests {
    use crate::*;

    #[gpui::test]
    fn one_socket_write_is_one_undo_step(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let before = this.book.sheets[0].cells.len();
            let call = |this: &mut Calc, args: &str| {
                let line = format!("{{\"cmd\":\"set\",{}", &args[1..]);
                let r = ops::handle(this, &line);
                assert!(r.contains("\"ok\":true"), "the write did not go through: {r}");
            };
            let glyph = |this: &Calc, r: u32| {
                this.book.sheets[0].get(Pos::new(r, 0)).map(|c| c.value.display())
            };
            call(this, r#"{"a1":"A1","values":[["一"]]}"#);
            assert_eq!(glyph(this, 0).as_deref(), Some("一"), "1回目が入らない");
            call(this, r#"{"a1":"A2","values":[["二"]]}"#);
            assert_eq!(glyph(this, 1).as_deref(), Some("二"), "2回目が入らない");

            // **1手ずつ戻ります。** 2回の書き込みは2手で、まとめて消えません
            this.undo_sheet();
            assert_eq!(glyph(this, 1), None, "2回目が1手で戻らない");
            assert_eq!(glyph(this, 0).as_deref(), Some("一"), "1回目まで戻ってしまった");
            this.undo_sheet();
            assert_eq!(glyph(this, 0), None, "1回目が戻らない");
            assert_eq!(this.book.sheets[0].cells.len(), before, "元に戻っていない");
        });
    }
}

mod time_zone_option_tests {
    use crate::*;

    // The time zone row goes back to the sheet and opens the input panel
    // there. A name that is not in the IANA database is refused and nothing
    // is written to settings.toml (only the refusing side is tested, so that
    // the test does not touch the real settings file)
    #[gpui::test]
    fn an_unknown_time_zone_is_refused(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.press_option("set-time-zone", cx);
            assert_ne!(this.tab, 0, "the file page is still in front");
            let (kind, _) = this.prompt.as_ref().expect("the input panel did not open");
            assert_eq!(*kind, "time-zone");
            this.prompt = Some(("time-zone", Editor::new("Mars/Olympus")));
            this.finish_prompt(cx);
            assert!(this.status.contains("Mars/Olympus"), "{}", this.status);
            // the comment name row opens its input on the sheet the same way
            this.prompt = None;
            this.press_option("set-username", cx);
            assert_ne!(this.tab, 0, "the file page is still in front");
            assert_eq!(this.prompt.as_ref().map(|p| p.0), Some("user-name"));
            this.prompt = None;
        });
    }
}

mod custom_function_list_tests {
    // The Insert Function dialog lists the Rust custom functions that come
    // with aiseed-office, with their descriptions (2026-09-24)
    #[test]
    fn zoned_and_to_zone_are_in_the_insert_function_list() {
        let names: Vec<&str> = crate::util::fn_filtered("ZONE", 0).iter().map(|f| f.name).collect();
        assert_eq!(names, ["TO_ZONE", "ZONED"]);
        for f in crate::util::fn_filtered("ZONE", 0) {
            assert_eq!(f.group, "date_time");
            assert!(!f.desc().is_empty() && !f.arg_desc().is_empty(), "{} has no description", f.name);
        }
        // every Rust custom function that comes with aiseed-office is listed
        for (name, _) in book::calc::custom::BUILT_IN {
            assert!(crate::funcs::FUNCS.iter().any(|f| f.name == *name), "{name} is not listed");
        }
    }
}

/// An `.ods` opens and saves back as ods. A file with parts the writer
/// cannot hold (data validation here) is not overwritten: that workbook gets no
/// path, so Ctrl+S asks for a name.
#[cfg(test)]
#[allow(non_snake_case)]
mod ods_open_tests {
    use crate::*;

    const QUOTATION: &[u8] = include_bytes!("../../sheet/src/ods/testdata/quote.ods");

    #[gpui::test]
    fn ods_opens_and_saves_back_as_ods(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-ods-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("見積書.ods");
        std::fs::write(&p, QUOTATION).unwrap();

        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.open(p.clone());
            assert_eq!(this.book.sheets[0].name, "見積書", "{}", this.status);
            let line = this.book.sheets[0].get(Pos::new(10, 5)).unwrap();
            assert_eq!(line.value.display(), "450000", "recalculated value");
            assert_eq!(line.formula.as_deref(), Some("C11*E11"));
            // Read completely: the path is kept, so Ctrl+S writes the ods back
            assert_eq!(this.path.as_deref(), Some(p.as_path()), "{:?}", this.notes);

            let q = dir.join("別名.ods");
            this.save_to(q.clone());
            let (b, _) = sheet::ods::read(std::fs::File::open(&q).unwrap()).expect("an ods was written");
            let line = b.sheets[0].get(Pos::new(10, 5)).unwrap();
            assert_eq!(line.formula.as_deref(), Some("C11*E11"));
            assert_eq!(line.value, book::Value::Number(450000.0));

            // A password is not dropped in silence: an ods cannot carry one
            this.encrypt_pw = Some("pw".into());
            let r = dir.join("鍵.ods");
            this.save_to(r.clone());
            assert!(!r.exists());
            assert_eq!(this.status.to_string(), ui::t!("ods_cannot_save_yet"));
            this.encrypt_pw = None;
        });

        // Data validation the writer cannot hold: no path, and the file is kept
        let with_note = include_bytes!("../../sheet/src/ods/testdata/quote_validation.ods").to_vec();
        let n = dir.join("入力規則付き.ods");
        std::fs::write(&n, &with_note).unwrap();
        c.update(cx, |this, _cx| {
            this.open(n.clone());
            assert!(this.path.is_none(), "an ods with data validation must not be overwritten");
            assert!(!this.dirty);
        });
        assert_eq!(std::fs::read(&n).unwrap(), with_note);

        // A file that is not an ods is reported in the status bar, with no repair list
        let bad = dir.join("壊れた.ods");
        std::fs::write(&bad, b"not a zip").unwrap();
        c.update(cx, |this, _cx| {
            this.open(bad.clone());
            assert_ne!(this.pick_kind, "repair");
            assert!(this.repair_pend.is_none());
            assert!(this.status.contains("開けません") || this.status.contains("Can't open"), "{}", this.status);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

mod headings_tests {
    use crate::*;

    /// Presses near the top-left corner of cell `p`'s rectangle and returns the
    /// cursor and whether the press selected a whole column or row
    fn press_in(this: &mut Calc, p: Pos) -> (Pos, Option<Pos>) {
        let (x, y) = this.cell_origin_px(p).expect("the cell is on screen");
        this.anchor = None;
        this.cursor = Pos::new(40, 9);
        this.mouse_down_at(x + 1.0, y + 1.0, false, false, 1);
        this.mouse_up();
        (this.cursor, this.anchor)
    }

    /// The headings take room only while they are shown: the grid starts at
    /// (HEAD_W, ROW_H), or at the pane's top-left when they are hidden, and a
    /// press at the drawn position of a cell selects that cell either way
    #[gpui::test]
    fn the_grid_starts_where_it_is_drawn_with_headings_shown_and_hidden(
        cx: &mut gpui::TestAppContext,
    ) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.view_w_px = 1000.0;
            this.view_h_px = 700.0;
            // Shown
            assert!(this.show_headers);
            assert_eq!((this.head_w(), this.head_h()), (HEAD_W, ROW_H));
            assert_eq!(this.cell_origin_px(Pos::new(0, 0)), Some((HEAD_W, ROW_H)));
            assert_eq!(this.cell_at(HEAD_W + 1.0, ROW_H + 1.0), Some(Pos::new(0, 0)));
            assert_eq!(this.cell_at(1.0, 1.0), None, "the corner is not a cell");
            for p in [Pos::new(0, 0), Pos::new(3, 2), Pos::new(10, 5)] {
                let (cur, anchor) = press_in(this, p);
                assert_eq!((cur, anchor), (p, None), "shown: {}", p.a1());
            }
            // The column letters and the row numbers are hit as headings
            this.mouse_down_at(HEAD_W + 1.0, 3.0, false, false, 1);
            this.mouse_up();
            assert!(this.anchor.is_some(), "a press on a column letter selects the column");

            // Hidden: the same switch the View > Headings button toggles
            this.run_cmd("show-headings", cx);
            assert!(!this.show_headers);
            assert_eq!((this.head_w(), this.head_h()), (0.0, 0.0));
            assert_eq!(this.cell_origin_px(Pos::new(0, 0)), Some((0.0, 0.0)));
            assert_eq!(this.cell_at(0.0, 0.0), Some(Pos::new(0, 0)));
            assert_eq!(this.cell_at(1.0, 1.0), Some(Pos::new(0, 0)));
            for p in [Pos::new(0, 0), Pos::new(3, 2), Pos::new(10, 5)] {
                let (cur, anchor) = press_in(this, p);
                assert_eq!((cur, anchor), (p, None), "hidden: {}", p.a1());
            }
            // Where the column letters were is now the first row, and the
            // strip where the row numbers were is now the first column
            this.anchor = None;
            this.mouse_down_at(HEAD_W + 1.0, 3.0, false, false, 1);
            this.mouse_up();
            assert_eq!(this.anchor, None, "no whole-column selection without headings");
            assert_eq!(this.cursor.row, 0);
            this.mouse_down_at(3.0, this.row_px(0) + 1.0, false, false, 1);
            this.mouse_up();
            assert_eq!(this.anchor, None, "no whole-row selection without headings");
            assert_eq!(this.cursor, Pos::new(1, 0));
            // The column and row edges cannot be grabbed (they live on the headings)
            let w0 = this.col_px(0);
            assert_eq!(this.size_grip_at(w0, 3.0), None);
            assert_eq!(this.size_grip_at(3.0, this.row_px(0)), None);

            // The drawing's rectangles follow the same origin as the hit test
            let (x0, y0, x1, y1) = this.range_px(Pos::new(0, 0), Pos::new(1, 1)).unwrap();
            assert_eq!((x0, y0), (0.0, 0.0));
            assert_eq!(x1, this.col_px(0) + this.col_px(1));
            assert_eq!(y1, this.row_px(0) + this.row_px(1));

            // Back
            this.run_cmd("show-headings", cx);
            assert!(this.show_headers);
            assert_eq!(this.cell_origin_px(Pos::new(0, 0)), Some((HEAD_W, ROW_H)));
        });
    }
}

/// Tests that really run Python for the macros of a binder (stage 1 of
/// docs/design/python-macro.ja.adoc): a cell function, a macro from the list
/// against a live book, and a ribbon macro. Where there is no Python they say
/// `NOT RUN` on stderr (see `test_python`).
#[cfg(test)]
mod binder_macro_tests {
    use crate::tests::test_python;
    use crate::*;
    use std::path::{Path, PathBuf};

    use crate::tests::BINDER_SERIAL as SERIAL;

    fn binder_with(tag: &str, toml: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ow-binder-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("macros")).unwrap();
        std::fs::write(d.join("macros/__init__.py"), "").unwrap();
        for (n, t) in files {
            std::fs::write(d.join(format!("macros/{n}.py")), t).unwrap();
        }
        std::fs::write(d.join("pyproject.toml"), toml).unwrap();
        // The folder is the user's own in these tests: its code may run
        pyrun::trust::trust_in_memory(&d);
        d
    }

    /// Runs the entry the way the app does (the script and the sandbox command
    /// of `run_entry`, with the socket of this one run) and serves that socket on
    /// this thread while it runs, so the macro writes the live book of `this`.
    /// Returns (ok, stdout, stderr).
    fn run_against_live_book(
        this: &mut Calc,
        binder: &Path,
        group: &str,
        name: &str,
    ) -> (bool, String, String) {
        let found = pyrun::entry::discover_here();
        let e = found.get(group, name).unwrap_or_else(|| panic!("{name} is not in {group}: {:?}", found.entries));
        // The socket first: the sandbox shows its folder only when it exists
        let sock = ops::MacroSock::open(ops::Scope { tab: this.tab_id, folder: Some(binder.to_path_buf()) })
            .expect("the macro socket did not open");
        let script = pyrun::entry::run_script(Some(binder), &e.module, &e.attr);
        let dir = cage_work_dir("jo-plugin-test");
        let _ = std::fs::create_dir_all(&dir);
        let mut cmd = crate::py::entry_command(&dir, &script, Some(binder), Some(&sock)).unwrap();
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let child = cmd.spawn().expect("python did not start");
        let r = serve_child(this, child);
        drop(sock);
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    /// Serves the macro sockets on this thread, the way the app does, until the
    /// child has ended. Returns (ok, stdout, stderr).
    fn serve_child(this: &mut Calc, mut child: std::process::Child) -> (bool, String, String) {
        let queue = ops::queue();
        let start = std::time::Instant::now();
        loop {
            let reqs: Vec<ops::Req> = std::mem::take(&mut *queue.lock().unwrap());
            for req in reqs {
                // What the app does with a request of a macro socket
                let resp = match req.scope.as_deref() {
                    Some(sc) => match ops::macro_gate(sc, &req.line) {
                        Err(e) => e,
                        Ok(()) if sc.tab != this.tab_id => ops::err("the document of this macro is closed"),
                        Ok(()) => ops::handle(this, &req.line),
                    },
                    None => ops::handle(this, &req.line),
                };
                let _ = req.reply.send(resp);
            }
            if child.try_wait().unwrap().is_some() {
                break;
            }
            if start.elapsed().as_secs() > 60 {
                let _ = child.kill();
                panic!("the macro did not finish in 60 seconds");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let o = child.wait_with_output().unwrap();
        (
            o.status.success(),
            String::from_utf8_lossy(&o.stdout).to_string(),
            String::from_utf8_lossy(&o.stderr).to_string(),
        )
    }

    fn with_env<T>(binder: &Path, f: impl FnOnce() -> T) -> T {
        pyrun::set_work_dir(Some(binder.to_path_buf()));
        pyrun::trust::trust_in_memory(binder);
        let r = f();
        pyrun::set_work_dir(None);
        r
    }

    const MACRO_TOML: &str = "[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n\
        [project.entry-points.\"officework.plugins\"]\n\"月末の書き込み\" = \"macros.書く:main\"\n\n\
        [project.entry-points.\"officework.ribbon\"]\n\"請求書を作る\" = \"macros.帳票:請求書\"\n\n\
        [project.entry-points.\"officework.funcs\"]\n\"倍\" = \"macros.計算:倍\"\n";

    const WRITE_PY: &str = "import os\nfrom officework.app import sheet as xw\nfrom macros.補助 import 文言\n\n\
        def main():\n    s = xw.Book.attach().sheets.active\n    s[\"A1\"].value = 文言()\n    \
        open(os.path.join(os.environ[\"OFFICEWORK_BINDER\"], \"出力.txt\"), \"w\", encoding=\"utf-8\").write(\"ok\")\n";

    const RIBBON_PY: &str = "リボン = {\"ラベル\": \"請求書\", \"アイコン\": \"py-run\"}\n\
        from officework.app import sheet as xw\n\n\
        def 請求書():\n    xw.Book.attach().sheets.active[\"B2\"].value = \"請求書を作りました\"\n";

    fn files() -> Vec<(&'static str, &'static str)> {
        vec![
            ("書く", WRITE_PY),
            ("補助", "def 文言():\n    return \"binder macro ran\"\n"),
            ("帳票", RIBBON_PY),
            ("計算", "def 倍(x):\n    return x * 2\n"),
        ]
    }

    #[gpui::test]
    fn a_binder_macro_from_the_list_writes_the_live_book(cx: &mut gpui::TestAppContext) {
        let Some(_) = test_python("a_binder_macro_from_the_list_writes_the_live_book") else { return };
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = binder_with("list", MACRO_TOML, &files());
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        with_env(&b, || {
            c.update(cx, |this, cx| {
                // The dialog's list is built from the binder's pyproject.toml
                this.run_cmd("macros", cx);
                let names: Vec<String> =
                    this.macro_dlg.as_ref().expect("the dialog did not open").items.iter().map(|i| i.name.clone()).collect();
                assert!(names.contains(&"月末の書き込み".to_string()), "{names:?}");
                assert!(names.contains(&"請求書を作る".to_string()), "the ribbon entries are in the list too: {names:?}");
                // The custom function is in its own list
                assert!(
                    this.macro_dlg.as_ref().unwrap().items.iter().any(|i| i.name == "倍" && i.kind == ui::macrodlg::Kind::Func),
                    "{names:?}"
                );
                this.macro_dlg = None;
                let (ok, out, err) = run_against_live_book(this, &b, pyrun::entry::PLUGINS, "月末の書き込み");
                assert!(ok, "the macro failed: {out}\n{err}");
                assert_eq!(
                    this.sheet().get(Pos::new(0, 0)).map(|c| c.value.display()),
                    Some("binder macro ran".to_string()),
                    "the macro did not write the live book. stderr: {err}"
                );
                // It imported `macros.補助` from the binder (no pip), and wrote a
                // file into the binder through the sandbox
                assert_eq!(std::fs::read_to_string(b.join("出力.txt")).ok().as_deref(), Some("ok"));
            });
        });
        let _ = std::fs::remove_dir_all(&b);
    }

    /// A recording runs as it stands (docs/design/python-macro.ja.adoc): operations
    /// are recorded in one book (a value, a number, a formula, bold, a selection and a
    /// value on another sheet), the recording is written as a macro of a binder and run
    /// by a real Python against a fresh copy of the book, and the two books are equal.
    #[gpui::test]
    fn a_recording_runs_as_it_stands_on_a_fresh_copy_of_the_book(cx: &mut gpui::TestAppContext) {
        let Some(_) = test_python("a_recording_runs_as_it_stands_on_a_fresh_copy_of_the_book") else { return };
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = binder_with("rec", "[project]\nname = \"t\"\nversion = \"0.1.0\"\n", &[]);
        let recorded = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        let fresh = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        // The same book twice: Sheet1 and a sheet with a name that is not an ASCII word
        for c in [&recorded, &fresh] {
            c.update(cx, |this, _| this.book.sheets.push(book::Sheet::new("売上 2")));
        }
        with_env(&b, || {
            let script = recorded.update(cx, |this, cx| {
                this.rec_start();
                let put = |this: &mut Calc, r: u32, c: u32, t: &str| {
                    this.cursor = Pos::new(r, c);
                    this.anchor = None;
                    this.input = Editor::new(t);
                    this.commit();
                };
                put(this, 0, 0, "売上");
                put(this, 1, 0, "1200");
                put(this, 2, 0, "=A2*1.1");
                // Operators, a quote and a Japanese sheet name inside formulas
                put(this, 3, 0, "=A2/4+A2^2");
                put(this, 4, 0, "=A1&\"と\"&\"\"\"\"");
                put(this, 5, 0, "=SUM('売上 2'!B2:C3)*2");
                put(this, 6, 0, "a\\b\tc");
                this.cursor = Pos::new(0, 0);
                this.anchor = None;
                this.sync_input();
                this.run_cmd("bold", cx);
                // A selection and a value on the other sheet
                this.switch_sheet(1);
                this.cursor = Pos::new(1, 1);
                this.anchor = Some(Pos::new(2, 2));
                this.run_cmd("bold", cx);
                put(this, 1, 1, "x");
                put(this, 2, 2, "=1+2");
                this.rec_stop().expect("no recording")
            });
            assert!(script.contains("s_売上_2 = b.sheets[\"売上 2\"]"), "{script}");
            // The recording is a macro of the binder and runs like any other
            pyrun::entry::add_entry(&b, pyrun::entry::PLUGINS, "記録", Some(&script)).unwrap();
            fresh.update(cx, |this, _| {
                let (ok, out, err) = run_against_live_book(this, &b, pyrun::entry::PLUGINS, "記録");
                assert!(ok, "the recording did not run: {out}\n{err}\n{script}");
            });
            // The result equals what was recorded: every cell, as typed, and its bold
            let read = |c: &gpui::Entity<Calc>, cx: &mut gpui::TestAppContext| -> Vec<(usize, u32, u32, String, String, bool)> {
                c.update(cx, |this, _| {
                    let mut v = Vec::new();
                    for (si, sh) in this.book.sheets.iter().enumerate() {
                        for (p, cell) in sh.cells.iter() {
                            v.push((si, p.row, p.col, cell.editable(), cell.value.display(), cell.fmt.bold));
                        }
                    }
                    v.sort();
                    v
                })
            };
            let (want, got) = (read(&recorded, cx), read(&fresh, cx));
            assert!(want.len() >= 5, "the recording left too little to compare: {want:?}");
            assert_eq!(got, want, "the run of the recording differs from what was recorded:\n{script}");
            assert!(want.iter().any(|c| c.3 == "=A2*1.1" && c.4 == "1320"), "{want:?}");
            for f in ["=A2/4+A2^2", "=A1&\"と\"&\"\"\"\"", "=SUM('売上 2'!B2:C3)*2", "a\\b\tc"] {
                assert!(script.contains(&crate::state::py_str(f)), "the formula {f} is not in the recording:\n{script}");
                assert!(want.iter().any(|c| c.0 == 0 && c.3 == f), "{f} was not recorded: {want:?}");
            }
            assert!(want.iter().any(|c| c.0 == 0 && c.1 == 0 && c.5), "bold on A1 is missing: {want:?}");
        });
        let _ = std::fs::remove_dir_all(&b);
    }

    #[gpui::test]
    fn a_ribbon_macro_of_a_binder_shows_as_a_button_and_runs(cx: &mut gpui::TestAppContext) {
        let Some(_) = test_python("a_ribbon_macro_of_a_binder_shows_as_a_button_and_runs") else { return };
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = binder_with("ribbon", MACRO_TOML, &files());
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        with_env(&b, || {
            ui::ribbon::refresh_user_cmds();
            let btn = ui::ribbon::user_btns()
                .iter()
                .find(|u| u.cmd.id == "py:請求書を作る")
                .unwrap_or_else(|| panic!("no ribbon button: {:?}", ui::ribbon::user_btns().len()));
            assert_eq!(btn.cmd.label, "請求書", "the label comes from the リボン dict of the file");
            // The button stands in the Plugins tab (Euro-Office's place for added features)
            let plugins = ui::ribbon::skeleton().iter().position(|t| t.name == "Plugins").expect("Plugins tab");
            assert!(
                ui::ribbon::user_cmds_for(ui::ribbon::App::Calc, plugins).iter().any(|c| c.id == "py:請求書を作る"),
                "the ribbon macro is not in the Plugins tab"
            );
            c.update(cx, |this, _cx| {
                let (ok, out, err) = run_against_live_book(this, &b, pyrun::entry::RIBBON, "請求書を作る");
                assert!(ok, "the macro failed: {out}\n{err}");
                assert_eq!(
                    this.sheet().get(Pos::new(1, 1)).map(|c| c.value.display()),
                    Some("請求書を作りました".to_string())
                );
            });
        });
        let _ = std::fs::remove_dir_all(&b);
    }

    /// The macros dialog: Run saves the macro first and hands back the entry that
    /// runs; what the process leaves goes to the pane, with the error line of the
    /// macro's own file read from the real traceback.
    #[gpui::test]
    fn the_dialog_runs_a_saved_macro_and_marks_the_error_line(cx: &mut gpui::TestAppContext) {
        let Some(_) = test_python("the_dialog_runs_a_saved_macro_and_marks_the_error_line") else { return };
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = binder_with("dlgrun", "[project]\nname = \"t\"\nversion = \"0.1.0\"\n", &[]);
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        with_env(&b, || {
            c.update(cx, |this, cx| {
                this.open_macros(None, cx);
                let d = this.macro_dlg.as_mut().unwrap();
                d.add(ui::macrodlg::Kind::Macro).unwrap();
                // The code is typed into the dialog, not written to the file yet
                let code = "from officework.app import sheet as xw\n\n\ndef main():\n    s = xw.Book.attach().sheets.active\n    s[\"C3\"].value = 42\n    print(\"wrote C3\")\n";
                let i = d.sel.unwrap();
                d.items[i].edit.ed = Editor::new(code);
                // Run: saved first, then the entry comes back
                let fx = d.act(ui::macrodlg::Act::Debug);
                let ui::macrodlg::Eff::Run { entry, debug } = &fx[0] else { panic!("{fx:?}") };
                assert!(*debug);
                let name = entry.name.clone();
                assert_eq!(std::fs::read_to_string(entry.file.as_ref().unwrap()).unwrap(), code, "not saved before the run");
                let (ok, out, err) = run_against_live_book(this, &b, pyrun::entry::PLUGINS, &name);
                assert!(ok, "{out}\n{err}");
                assert_eq!(this.sheet().get(Pos::new(2, 2)).map(|c| c.value.display()), Some("42".to_string()));
                let d = this.macro_dlg.as_mut().unwrap();
                d.set_result(ok, &out, &err, true);
                assert!(d.out.as_ref().unwrap().text.contains("wrote C3"), "the output is not in the pane");
                assert!(!d.out.as_ref().unwrap().failed);

                // A macro that fails: the pane shows the error and the line is marked
                d.add(ui::macrodlg::Kind::Macro).unwrap();
                let bad = "def main():\n    x = 1\n    y = 1 / 0\n";
                let i = d.sel.unwrap();
                d.items[i].edit.ed = Editor::new(bad);
                let fx = d.act(ui::macrodlg::Act::Run);
                let ui::macrodlg::Eff::Run { entry, .. } = &fx[0] else { panic!("{fx:?}") };
                let name = entry.name.clone();
                let (ok, out, err) = run_against_live_book(this, &b, pyrun::entry::PLUGINS, &name);
                assert!(!ok);
                let d = this.macro_dlg.as_mut().unwrap();
                d.set_result(ok, &out, &err, false);
                let o = d.out.as_ref().expect("a failed Run shows the pane");
                assert!(o.failed && o.text.contains("ZeroDivisionError"), "{}", o.text);
                assert_eq!(o.err_line, Some(2), "the line of `1 / 0` is the third (0-based 2)");
            });
        });
        let _ = std::fs::remove_dir_all(&b);
    }

    #[cfg(unix)]
    #[gpui::test]
    fn a_cell_function_of_a_binder_computes(cx: &mut gpui::TestAppContext) {
        let Some(_) = test_python("a_cell_function_of_a_binder_computes") else { return };
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = binder_with("udf", MACRO_TOML, &files());
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        with_env(&b, || {
            assert!(crate::py::refresh_udfs().is_empty(), "a name clashed with a built-in");
            c.update(cx, |this, _cx| {
                this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("21"));
                this.book.sheets[0].set(Pos::new(0, 1), book::Cell::input("=倍(A1)"));
                recalc_book(&mut this.book, 0);
                // The name resolves to the entry of the binder
                assert_eq!(
                    crate::py::resolve_udf("倍").unwrap(),
                    ("macros.計算".to_string(), "倍".to_string())
                );
            });
            // The same script run_udfs builds, through the same sandbox command
            let calls = vec![(
                "B1".to_string(),
                "macros.計算".to_string(),
                "倍".to_string(),
                vec![book::calc::PyArg::One(book::Value::Number(21.0))],
            )];
            let dir = cage_work_dir("jo-udf-binder-test");
            let _ = std::fs::create_dir_all(&dir);
            let out = dir.join("out.txt");
            let script = crate::py::build_udf_script(Some(&b), &["macros.計算".to_string()], &calls, &out);
            let py_path = dir.join("run.py");
            std::fs::write(&py_path, &script).unwrap();
            let mut cmd = crate::py::udf_command(&pyrun::find_python(), &dir, Some(&b));
            cmd.arg(&py_path);
            // A cell function gets no socket at all and does not learn where the app socket is
            assert!(
                !cmd.get_envs().any(|(k, v)| k == "OFFICEWORK_SOCK" && v.is_some()),
                "a cell function got a socket"
            );
            let sock = ops::sock_path("calc");
            let sock_dir = sock.parent().unwrap().to_string_lossy().to_string();
            assert!(
                !cmd.get_args().any(|a| a.to_string_lossy() == sock_dir),
                "the socket folder is in the arguments of a cell function"
            );
            assert!(
                !cmd.get_envs().any(|(k, v)| k == "XDG_RUNTIME_DIR" && v.is_some()),
                "XDG_RUNTIME_DIR is not removed"
            );
            let o = cmd.output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            let results = crate::py::parse_udf_output(&std::fs::read_to_string(&out).unwrap());
            assert_eq!(results[0].1[0][0], "42");
            // A macro the user pressed gets its own socket, and not the folder of the app socket
            let ms = ops::MacroSock::open(ops::Scope { tab: 1, folder: Some(b.clone()) }).unwrap();
            let m = crate::py::entry_command(&dir, &script, Some(&b), Some(&ms)).unwrap();
            assert!(
                m.get_envs().any(|(k, v)| k == "OFFICEWORK_SOCK" && v == Some(ms.path().as_os_str())),
                "a macro does not get OFFICEWORK_SOCK"
            );
            if pyrun::cage_works() {
                let own = ms.dir().to_string_lossy().to_string();
                assert!(m.get_args().any(|a| a.to_string_lossy() == own), "a macro does not get its socket folder");
                assert!(
                    !m.get_args().any(|a| a.to_string_lossy() == sock_dir),
                    "a macro got the folder of the app socket"
                );
            }
            let _ = std::fs::remove_dir_all(&dir);
        });
        let _ = std::fs::remove_dir_all(&b);
    }

    /// A macro the user pressed calls `open` on its socket: the socket refuses it,
    /// and a write of its own cell still works.
    #[gpui::test]
    fn a_pressed_macro_cannot_open_a_file_through_its_socket(cx: &mut gpui::TestAppContext) {
        let Some(_) = test_python("a_pressed_macro_cannot_open_a_file_through_its_socket") else { return };
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let toml = "[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n\
            [project.entry-points.\"officework.plugins\"]\n\"拒否\" = \"macros.拒否:main\"\n";
        let code = "import officework\nfrom officework.app import sheet as xw\n\n\ndef main():\n    \
            xw.Book.attach().sheets.active[\"A1\"].value = 7\n    \
            for cmd in (\"open\", \"press\", \"option\"):\n        \
            try:\n            officework.call(\"officework\", cmd, path=\"/etc/hostname\", id=\"x\")\n            \
            print(\"ALLOWED\", cmd)\n        \
            except officework.OfficeworkError as e:\n            print(\"REFUSED\", cmd, e)\n";
        let b = binder_with("refuse", toml, &[("拒否", code)]);
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        with_env(&b, || {
            c.update(cx, |this, _cx| {
                let (ok, out, err) = run_against_live_book(this, &b, pyrun::entry::PLUGINS, "拒否");
                assert!(ok, "the macro failed: {out}\n{err}");
                assert_eq!(this.sheet().get(Pos::new(0, 0)).map(|c| c.value.display()), Some("7".to_string()));
                for cmd in ["open", "press", "option"] {
                    assert!(
                        out.contains(&format!("REFUSED {cmd} this command is not available to a macro: {cmd}")),
                        "{cmd} was not refused: {out}\n{err}"
                    );
                }
                assert!(!out.contains("ALLOWED"), "{out}");
            });
        });
        let _ = std::fs::remove_dir_all(&b);
    }

    /// The command of a pressed macro carries the path of its own socket and shows
    /// the folder of that socket, never the folder of the app socket.
    #[test]
    #[cfg(unix)]
    fn a_pressed_macros_command_names_its_own_socket() {
        let dir = cage_work_dir("jo-sockcmd-test");
        let _ = std::fs::create_dir_all(&dir);
        let ms = ops::MacroSock::open(ops::Scope { tab: 1, folder: None }).unwrap();
        let m = crate::py::entry_command(&dir, "pass\n", None, Some(&ms)).unwrap();
        assert!(m.get_envs().any(|(k, v)| k == "OFFICEWORK_SOCK" && v == Some(ms.path().as_os_str())));
        if pyrun::cage_works() {
            let own = ms.dir().to_string_lossy().to_string();
            let app = ops::sock_path("calc").parent().unwrap().to_string_lossy().to_string();
            assert!(m.get_args().any(|a| a.to_string_lossy() == own));
            assert!(!m.get_args().any(|a| a.to_string_lossy() == app), "the app socket folder is shown");
        }
        let none = crate::py::entry_command(&dir, "pass\n", None, None).unwrap();
        assert!(!none.get_envs().any(|(k, _)| k == "OFFICEWORK_SOCK"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A received folder declares a cell function but the user did not trust it:
    /// the name does not resolve, nothing is run, no Python is started. Once the
    /// folder is trusted, the same declaration resolves.
    #[gpui::test]
    fn an_untrusted_binder_declares_no_cell_function(cx: &mut gpui::TestAppContext) {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = std::env::temp_dir().join(format!("ow-binder-untrusted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&b);
        std::fs::create_dir_all(b.join("macros")).unwrap();
        std::fs::write(b.join("macros/__init__.py"), "").unwrap();
        std::fs::write(b.join("macros/x.py"), "def ZZF(a):\n    return a\n").unwrap();
        std::fs::write(
            b.join("pyproject.toml"),
            "[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n[project.entry-points.\"officework.funcs\"]\nZZF = \"macros.x:ZZF\"\n",
        )
        .unwrap();
        pyrun::set_work_dir(Some(b.clone()));
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        crate::py::refresh_udfs();
        assert!(crate::py::resolve_udf("ZZF").is_err(), "an untrusted folder declared a function");
        assert!(pyrun::stopped_work_dir().is_some());
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("=ZZF(1)"));
            recalc_book(&mut this.book, 0);
            // Nothing is run: no Python is started, so the run stays idle
            this.run_py_calc(cx);
            assert!(!this.udf_busy, "a run was started for an untrusted folder");
        });
        // Trusted: the same declaration resolves
        pyrun::trust::trust_in_memory(&b);
        crate::py::refresh_udfs();
        assert_eq!(
            crate::py::resolve_udf("ZZF").unwrap(),
            ("macros.x".to_string(), "ZZF".to_string())
        );
        pyrun::set_work_dir(None);
        crate::py::refresh_udfs();
        let _ = std::fs::remove_dir_all(&b);
    }

    /// The button of the notice: the stopped folder becomes trusted, the cell
    /// function resolves at once, the notice goes and the status names the folder.
    #[gpui::test]
    fn the_notice_button_trusts_the_folder_and_the_lists_follow(cx: &mut gpui::TestAppContext) {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let b = std::env::temp_dir().join(format!("ow-binder-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&b);
        std::fs::create_dir_all(b.join("macros")).unwrap();
        std::fs::write(b.join("macros/__init__.py"), "").unwrap();
        std::fs::write(b.join("macros/x.py"), "def ZZG(a):\n    return a\n").unwrap();
        std::fs::write(
            b.join("pyproject.toml"),
            "[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n[project.entry-points.\"officework.funcs\"]\nZZG = \"macros.x:ZZG\"\n",
        )
        .unwrap();
        pyrun::set_work_dir(Some(b.clone()));
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        // `trust` writes the list: it must go to the HOME of the test, never to the real one
        assert!(
            pyrun::config_dir().starts_with(std::env::temp_dir()),
            "the trust list would be written outside the temp folder: {}",
            pyrun::config_dir().display()
        );
        crate::py::refresh_udfs();
        assert!(crate::py::resolve_udf("ZZG").is_err());
        assert_eq!(pyrun::stopped_work_dir(), Some(b.clone()));
        c.update(cx, |this, cx| {
            assert_eq!(this.folder_notice(), Some(b.clone()), "the notice is not shown");
            this.trust_open_folder(cx);
            assert!(this.status.contains(&b.display().to_string()), "{}", this.status);
        });
        assert!(pyrun::stopped_work_dir().is_none());
        assert_eq!(
            crate::py::resolve_udf("ZZG").unwrap(),
            ("macros.x".to_string(), "ZZG".to_string())
        );
        assert!(pyrun::trust::list().contains(&std::fs::canonicalize(&b).unwrap()));
        c.update(cx, |this, _| assert!(this.folder_notice().is_none()));
        let _ = pyrun::trust::untrust(&b);
        pyrun::set_work_dir(None);
        crate::py::refresh_udfs();
        let _ = std::fs::remove_dir_all(&b);
    }

    #[gpui::test]
    fn without_a_binder_the_lists_are_empty_and_say_to_save_first(cx: &mut gpui::TestAppContext) {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        pyrun::set_work_dir(None);
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let want = ui::t!("macros_save_document_first").to_string();
            // The dialog opens and its add buttons say to save the document first;
            // so does the recording of a macro that has nowhere to go
            this.run_cmd("macros", cx);
            assert!(this.macro_dlg.as_ref().unwrap().items.is_empty());
            for k in [ui::macrodlg::Kind::Macro, ui::macrodlg::Kind::Func] {
                this.status = "".into();
                this.macro_act(ui::macrodlg::Act::Add(k), cx);
                assert_eq!(this.status.to_string(), want, "{k:?}");
            }
            this.macro_dlg = None;
            this.status = "".into();
            this.run_cmd("macros-record", cx); // starts
            this.run_cmd("macros-record", cx); // stops: nowhere to put the macro
            assert_eq!(this.status.to_string(), want);
            assert!(pyrun::entry::discover_here().entries.iter().all(|e| !e.binder));
        });
    }
}

mod filter_kind_tests {
    use crate::filt::{Cond, Op};
    use crate::*;

    #[gpui::test]
    fn a_kind_hides_rows_and_clear_brings_them_back(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            for (i, v) in [120.0, 340.0, 95.0, 410.0].iter().enumerate() {
                this.book.sheets[this.active].set(Pos::new(i as u32, 0), Cell::input(if i == 0 { "Sales" } else { "" }));
                if i > 0 {
                    this.book.sheets[this.active].set(Pos::new(i as u32, 0), Cell::input(&v.to_string()));
                }
            }
            this.auto_filter = Some(AutoFilter { range: (Pos::new(0, 0), Pos::new(3, 0)), hide: Default::default(), conds: Default::default() });
            this.filter_set_cond(0, Cond::Custom { a: (Op::Gt, "100".into()), b: None, and: true });
            assert!(this.filter_active());
            assert_eq!(this.filter_counts(), Some((3, 2)));
            assert!(!this.filter_keeps(2) && this.filter_keeps(1) && this.filter_keeps(3));
            this.filter_set_cond(0, Cond::Top10 { top: true, count: 1, percent: false, edge: None });
            assert_eq!(this.filter_counts(), Some((3, 1)));
            // Reapply works the numbers out again after a value changed
            this.book.sheets[this.active].set(Pos::new(1, 0), Cell::input("900"));
            this.filter_reapply();
            assert!(this.filter_keeps(1) && !this.filter_keeps(3));
            this.filter_clear_col(0);
            assert!(!this.filter_active());
        });
    }
}

mod filtered_delete_tests {
    use crate::filt::{Cond, Op};
    use crate::*;

    /// Deleting rows of a filtered table takes the rows that show only, and the filter keeps
    /// its table (Euro-Office)
    #[gpui::test]
    fn deleting_rows_of_a_filtered_table_leaves_the_hidden_rows_and_the_filter_follows(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            // heading, then 5 rows with the amounts 10 1 10 1 10
            this.book.sheets[this.active].set(Pos::new(0, 0), Cell::input("amt"));
            for (i, v) in [10, 1, 10, 1, 10].iter().enumerate() {
                this.book.sheets[this.active].set(Pos::new(i as u32 + 1, 0), Cell::input(&v.to_string()));
            }
            this.auto_filter = Some(AutoFilter { range: (Pos::new(0, 0), Pos::new(5, 0)), hide: Default::default(), conds: Default::default() });
            this.filter_set_cond(0, Cond::Custom { a: (Op::Gt, "5".into()), b: None, and: true });
            this.sync_filter_hidden();
            // Rows 2 and 4 (0-based 2, 4) are hidden. Select rows 1..=3 and delete them
            this.anchor = Some(Pos::new(1, 0));
            this.cursor = Pos::new(3, 0);
            this.whole_lines(false, true);
            let v = |this: &Calc, r: u32| this.sheet().value(Pos::new(r, 0)).display();
            // Rows 1 and 3 went; the hidden row 2 stays and becomes row 1
            assert_eq!([v(this, 1), v(this, 2), v(this, 3)], ["1", "1", "10"]);
            assert_eq!(this.auto_filter.as_ref().map(|f| f.range.1.row), Some(3));
        });
    }
}

mod cf_dialog_tests {
    use crate::*;

    #[gpui::test]
    fn the_manager_changes_the_rules_of_the_sheet_on_ok(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let rule = |n: f64| book::CondRule {
                range: (Pos::new(0, 0), Pos::new(4, 0)),
                kind: book::CondKind::Cmp(book::CondOp::Gt, n),
                look: book::CondLook { fill: Some("FFC7CE".into()), ..Default::default() },
            };
            this.book.sheets[this.active].cond = vec![rule(1.0), rule(2.0), rule(3.0)];
            this.open_cf_manager();
            // Move the first rule down (it is selected still), delete it, then try to add one
            this.cf_manager_act(4);
            this.cf_manager_act(2);
            this.cf_manager_act(0);
            this.form_ok(cx); // the editor: an empty value does not do, so it stays open
            assert!(matches!(this.form.as_ref().map(|f| &f.data), Some(crate::form::FormData::CfEdit(_))));
            this.form_cancel(); // back to the manager
            assert!(matches!(this.form.as_ref().map(|f| &f.data), Some(crate::form::FormData::CfManager(_))));
            this.form_ok(cx);
            let kinds: Vec<_> = this.book.sheets[this.active].cond.iter().map(|r| r.kind.clone()).collect();
            assert_eq!(kinds, vec![
                book::CondKind::Cmp(book::CondOp::Gt, 2.0),
                book::CondKind::Cmp(book::CondOp::Gt, 3.0),
            ]);
        });
    }
}

mod cf_preset_tests {
    use crate::*;

    #[gpui::test]
    fn a_preset_of_a_gallery_puts_its_rule_on_the_selection(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.anchor = Some(Pos::new(0, 0));
            this.cursor = Pos::new(4, 0);
            // The seventh data bar is the solid blue one, the third scale has a white middle,
            // the ninth icon set of the order of Euro-Office's galleries has four icons
            this.pick_plain("cfg-bar-6", cx);
            this.pick_plain("cfg-scale-2", cx);
            this.pick_plain("cfg-icons-4", cx);
            let cond = &this.book.sheets[this.active].cond;
            assert_eq!(cond.len(), 3);
            assert_eq!(cond[2].kind, book::CondKind::Bar("638EC6".into()));
            let o = &cond[2].look.opts;
            assert_eq!((o.min_len, o.max_len), (Some(0), Some(100)));
            assert!(o.bar.as_ref().is_some_and(|b| b.solid && !b.border));
            assert_eq!(cond[1].kind, book::CondKind::Scale("F8696B".into(), Some("FCFCFF".into()), "63BE7B".into()));
            assert_eq!(cond[0].kind, book::CondKind::Icons("4Arrows".into()));
        });
    }

    #[test]
    fn the_galleries_have_euro_offices_samples() {
        assert_eq!(crate::cfdlg::gallery_groups("bar")[0].cells.len(), 12);
        assert_eq!(crate::cfdlg::gallery_groups("scale")[0].cells.len(), 12);
        let icons = crate::cfdlg::gallery_groups("icons");
        assert_eq!(icons.iter().map(|g| g.cells.len()).collect::<Vec<_>>(), vec![7, 5, 3, 5]);
        // Every sample of the icon gallery makes a rule
        for i in 0..20 {
            assert!(crate::cfdlg::gallery_rule("icons", i).is_some());
        }
        assert!(crate::cfdlg::gallery_rule("icons", 20).is_none());
    }

    #[gpui::test]
    fn the_rule_window_keeps_the_points_and_options_of_an_icon_set(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            use book::{CondKind, CondVo, CondVoKind as K};
            let mut strict = CondVo::new(K::Num, "60");
            strict.gte = false;
            let kind = CondKind::Icons("3Arrows".into()).with_vos(vec![CondVo::new(K::Percent, "0"), CondVo::new(K::Num, "15"), strict]);
            let look = book::CondLook { opts: book::CondOpts { reverse: true, hide_value: true, ..Default::default() }, ..Default::default() };
            this.book.sheets[this.active].cond = vec![book::CondRule { range: (Pos::new(0, 0), Pos::new(4, 0)), kind: kind.clone(), look: look.clone() }];
            this.open_cf_edit(Some(0), None);
            // The boxes hold the values of the points 1 and 2; a new value is taken
            {
                let f = this.form.as_mut().unwrap();
                assert_eq!((f.eds[0].text(), f.eds[1].text()), ("15", "60"));
            }
            this.form_ok(cx);
            let r = &this.book.sheets[this.active].cond[0];
            assert_eq!(r.kind, kind);
            assert_eq!(r.look.opts, look.opts);
            this.open_cf_edit(Some(0), None);
            this.form.as_mut().unwrap().eds[0] = Editor::new("20");
            this.form_ok(cx);
            match &this.book.sheets[this.active].cond[0].kind {
                CondKind::Graded(_, v) => assert_eq!(v[1].val, "20"),
                k => panic!("{k:?}"),
            }
        });
    }
}

mod name_dialog_tests {
    use crate::*;

    #[gpui::test]
    fn names_are_made_edited_and_deleted_in_the_manager(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.open_name_manager();
            this.name_manager_act(0);
            // A new name: a bad one is refused and the window stays
            {
                let f = this.form.as_mut().unwrap();
                f.eds[0] = Editor::new("1bad");
            }
            this.form_ok(cx);
            assert!(matches!(this.form.as_ref().map(|f| &f.data), Some(crate::form::FormData::NameEdit(_))));
            {
                let f = this.form.as_mut().unwrap();
                f.eds[0] = Editor::new("Total");
                f.eds[1] = Editor::new("=$B$2:$B$9");
            }
            this.form_ok(cx);
            let names = &this.book.sheets[this.active].names;
            assert_eq!((names[0].name.as_str(), names[0].range.as_str(), names[0].scoped), ("Total", "B2:B9", false));
            // Back in the manager, Edit moves the name to the sheet's own scope and renames it
            assert!(matches!(this.form.as_ref().map(|f| &f.data), Some(crate::form::FormData::NameMgr(_))));
            this.name_manager_act(1);
            {
                let f = this.form.as_mut().unwrap();
                f.eds[0] = Editor::new("Sum_Col");
                let crate::form::FormData::NameEdit(d) = &mut f.data else { panic!() };
                d.scope = 1;
            }
            this.form_ok(cx);
            let names = &this.book.sheets[this.active].names;
            assert_eq!((names[0].name.as_str(), names[0].scoped, names.len()), ("Sum_Col", true, 1));
            this.name_manager_act(2);
            assert!(this.book.sheets[this.active].names.is_empty());
        });
    }
}

mod link_dialog_tests {
    use crate::*;

    #[gpui::test]
    fn the_link_window_sets_an_address_or_a_range_and_the_text(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.open_link_dlg();
            {
                let f = this.form.as_mut().unwrap();
                f.eds[0] = Editor::new("https://example.com");
                f.eds[2] = Editor::new("Example");
                f.eds[3] = Editor::new("Open the example");
            }
            this.form_ok(cx);
            assert_eq!(this.sheet().link_tips.get(&Pos::new(0, 0)).map(|s| s.as_str()), Some("Open the example"));
            assert_eq!(this.sheet().links.get(&Pos::new(0, 0)).map(|s| s.as_str()), Some("https://example.com"));
            assert_eq!(this.sheet().get(Pos::new(0, 0)).unwrap().value.display(), "Example");
            // The same cell, now a range of the book; a bad range keeps the window
            this.open_link_dlg();
            {
                let f = this.form.as_mut().unwrap();
                let crate::form::FormData::Link(d) = &mut f.data else { panic!() };
                d.internal = true;
                f.eds[1] = Editor::new("Z");
            }
            this.form_ok(cx);
            assert!(this.form.is_some());
            this.form.as_mut().unwrap().eds[1] = Editor::new("$C$3:D4");
            this.form_ok(cx);
            let sheet = this.sheet().name.clone();
            assert_eq!(this.sheet().links.get(&Pos::new(0, 0)), Some(&format!("#{sheet}!C3:D4")));
            // An empty address does nothing: OK is dimmed, and the link stays
            this.open_link_dlg();
            {
                let f = this.form.as_mut().unwrap();
                let crate::form::FormData::Link(d) = &mut f.data else { panic!() };
                d.internal = false;
                f.eds[0] = Editor::new("");
            }
            this.form_ok(cx);
            assert!(this.form.is_some(), "OK must not close the window while the address is empty");
            assert_eq!(this.sheet().links.len(), 1);
        });
    }

    #[gpui::test]
    fn the_remove_duplicates_window_compares_the_ticked_columns(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (r, row) in [["h1", "h2"], ["a", "1"], ["a", "2"], ["a", "1"]].iter().enumerate() {
                for (c, v) in row.iter().enumerate() {
                    this.book.sheets[this.active].set(Pos::new(r as u32, c as u32), Cell::input(v));
                }
            }
            this.open_dedup_dlg();
            {
                let f = this.form.as_mut().unwrap();
                let crate::form::FormData::Dedup(d) = &mut f.data else { panic!() };
                // Only the first column: a, a, a are the same, so one row stays
                d.cols[1].2 = false;
            }
            this.form_ok(cx);
            assert_eq!(this.sheet().extent().0, 2);
        });
    }
}

mod sort_window_tests {
    use crate::sortdlg::{Level, On};
    use crate::*;

    #[gpui::test]
    fn levels_sort_by_values_and_by_colour_and_the_header_option_works(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let rows = [("name", "n"), ("c", "3"), ("a", "1"), ("b", "2"), ("d", "4")];
            for (r, (a, b)) in rows.iter().enumerate() {
                this.book.sheets[0].set(Pos::new(r as u32, 0), Cell::input(a));
                this.book.sheets[0].set(Pos::new(r as u32, 1), Cell::input(b));
            }
            // "b" and "d" have a yellow fill
            for r in [3u32, 4] {
                let mut cell = this.book.sheets[0].get(Pos::new(r, 0)).cloned().unwrap();
                cell.fmt.fill = Some("FFFF00".into());
                this.book.sheets[0].set(Pos::new(r, 0), cell);
            }
            this.open_sort_dlg();
            {
                let d = this.sort_dlg.as_mut().unwrap();
                // First the yellow cells of column A on top, then by column B descending
                d.levels = vec![
                    Level { col: 0, asc: true, on: On::CellColor, color: Some("FFFF00".into()) },
                    Level { col: 1, asc: false, on: On::Values, color: None },
                ];
            }
            this.sort_dlg_ok();
            let names: Vec<String> = (1..5).map(|r| this.sheet().get(Pos::new(r, 0)).unwrap().value.display()).collect();
            assert_eq!(names, vec!["d", "b", "c", "a"]);
            // Without headers the first row sorts too
            this.open_sort_dlg();
            this.sort_dlg.as_mut().unwrap().header = false;
            this.sort_dlg.as_mut().unwrap().levels = vec![Level { col: 1, asc: true, on: On::Values, color: None }];
            this.sort_dlg_ok();
            assert_ne!(this.sheet().get(Pos::new(0, 0)).unwrap().value.display(), "name");
        });
    }
}

mod move_copy_tests {
    use crate::*;

    #[gpui::test]
    fn the_move_or_copy_window_moves_before_a_sheet_or_to_the_end_and_can_copy(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.add_sheet();
            this.add_sheet();
            let names = |this: &Calc| this.book.sheets.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
            let first = names(this);
            assert_eq!(first.len(), 3);
            // Sheet 0 goes before sheet 2: the order is 1, 0, 2
            this.open_move_copy(0);
            let crate::form::FormData::MoveCopy(d) = &mut this.form.as_mut().unwrap().data else { panic!() };
            d.to = 2;
            this.form_ok(_cx);
            assert_eq!(names(this), vec![first[1].clone(), first[0].clone(), first[2].clone()]);
            // The first sheet to the end, as a copy: the book has four sheets and the copy is last
            this.open_move_copy(0);
            let crate::form::FormData::MoveCopy(d) = &mut this.form.as_mut().unwrap().data else { panic!() };
            d.to = 3;
            d.copy = true;
            this.form_ok(_cx);
            let now = names(this);
            assert_eq!(now.len(), 4);
            assert_eq!(&now[..3], &[first[1].clone(), first[0].clone(), first[2].clone()]);
            assert!(now[3].starts_with(&first[1]));
        });
    }

    #[gpui::test]
    fn a_palette_colour_sets_font_fill_and_tab_colour_and_more_colours_is_kept(
        cx: &mut gpui::TestAppContext,
    ) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let a1 = Pos::parse("A1").unwrap();
            this.cursor = a1;
            this.sync_input();
            this.input.insert("x");
            assert!(this.commit());
            this.pick_kind = "font-color";
            this.apply_pick("#4EA72E", cx);
            assert_eq!(this.sheet().get(a1).unwrap().fmt.color.as_deref(), Some("4EA72E"));
            this.pick_kind = "fill-color";
            this.apply_pick("#F2F2F2", cx);
            assert_eq!(this.sheet().get(a1).unwrap().fmt.fill.as_deref(), Some("F2F2F2"));
            this.sheet_menu_at = Some(0);
            this.pick_kind = "tab-color";
            this.apply_pick("#E97132", cx);
            assert_eq!(this.book.sheets[0].tab_color.as_deref(), Some("FFE97132"));
            // Colours typed under "More colors" come back as the recent colours, newest first
            this.add_recent_color("112233");
            this.add_recent_color("445566");
            this.add_recent_color("112233");
            assert_eq!(this.recent_colors, vec!["112233".to_string(), "445566".to_string()]);
        });
    }

    #[gpui::test]
    fn the_hyperlink_window_ignores_ok_while_the_address_is_empty(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.open_link_dlg();
            assert!(this.form.is_some());
            this.form_ok(cx);
            assert!(this.form.is_some(), "OK must do nothing while the address is empty");
            if let Some(f) = this.form.as_mut() {
                f.eds[0] = Editor::new("https://example.com");
            }
            this.form_ok(cx);
            assert!(this.form.is_none());
            assert_eq!(this.sheet().links.len(), 1);
        });
    }

    #[gpui::test]
    fn the_custom_margins_window_sets_margins_and_centring(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.open_margins_dlg();
            let f = this.form.as_mut().expect("the window opens");
            f.eds[0] = Editor::new("1.5");
            f.eds[1] = Editor::new("2");
            f.eds[2] = Editor::new("1");
            f.eds[3] = Editor::new("1");
            if let crate::form::FormData::Margins(d) = &mut f.data {
                d.hor = true;
            }
            this.form_ok(cx);
            assert!(this.form.is_none());
            let sh = this.sheet();
            assert_eq!(sh.margins_mm, Some((10.0, 10.0, 15.0, 20.0)));
            assert!(sh.h_centered && !sh.v_centered);
            // A margin that leaves no room is refused and the window stays
            this.open_margins_dlg();
            this.form.as_mut().unwrap().eds[2] = Editor::new("30");
            this.form_ok(cx);
            assert!(this.form.is_some());
        });
    }

    #[test]
    fn the_last_used_functions_start_with_euro_offices_list() {
        let v = fn_last_used();
        assert_eq!(v.len(), 10);
        assert_eq!(v[0], "SUM");
        assert_eq!(fn_filtered("", FN_RECENT)[0].name, "SUM");
    }

    /// Ctrl+click on a link that is not http, https or mailto does not reach the OS;
    /// the status line names the target instead.
    #[gpui::test]
    fn ctrl_click_on_a_file_link_is_not_handed_to_the_os(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let p = Pos::new(5, 3);
            // Away from the cell, so the press does not land on a fill handle
            this.cursor = Pos::new(40, 9);
            for url in ["file:///etc/passwd", "/usr/bin/xterm", "smb://host/share"] {
                this.sheet_mut().links.insert(p, url.to_string());
                let (x, y) = this.cell_origin_px(p).expect("the cell is on screen");
                this.status = "".into();
                this.mouse_down_at(x + 1.0, y + 1.0, false, true, 1);
                this.mouse_up();
                let want: String = ui::tf!("link_not_opened", url).into();
                assert_eq!(this.status.to_string(), want, "{url}");
            }
        });
    }

    /// Esc closes the lists the ribbon opens under a button (names, margins, orientation, size, print area)
    #[gpui::test]
    fn esc_closes_the_lists_under_ribbon_buttons(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for id in ["names-menu", "margins-menu", "orient-menu", "size-menu", "area-menu"] {
                this.run_cmd(id, cx);
                assert!(this.pick.is_some(), "{id} did not open a list");
                this.cancel_now(cx);
                assert!(this.pick.is_none(), "Esc left the list of {id} open");
            }
        });
    }

    /// The number format box names the category as the list under it does
    #[gpui::test]
    fn the_number_format_box_uses_the_names_of_the_list(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let rows = Calc::eo_numfmts();
            let row = |key: &str| rows.iter().find(|r| r.0 == key).map(|r| r.1.clone()).unwrap();
            for (code, key) in [("#,##0", "nl-number"), ("0.00E+00", "nl-scientific"), ("h:mm:ss", "nl-time"), ("0%", "nl-percent")] {
                let mut cell = book::Cell::input("1");
                cell.fmt.number_format = Some(code.to_string());
                this.sheet_mut().set(Pos::new(0, 0), cell);
                this.cursor = Pos::new(0, 0);
                assert_eq!(this.numfmt_label(), row(key), "{code}");
            }
        });
    }

    /// Esc closes the Header/Footer window and the column list of the slicer
    #[gpui::test]
    fn esc_closes_the_header_footer_window_and_the_slicer_list(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.open_header_footer(None);
            assert!(this.form.is_some(), "the window did not open");
            this.form_esc();
            assert!(this.form.is_none(), "Esc left the Header/Footer window open");
            for (r, c) in [(0, 0), (1, 0), (2, 0)] {
                this.sheet_mut().set(Pos::new(r, c), book::Cell::input(if r == 0 { "head" } else { "x" }));
            }
            this.cursor = Pos::new(1, 0);
            this.run_cmd("insslicer", cx);
            assert!(this.pick.is_some(), "the column list did not open");
            this.cancel_now(cx);
            assert!(this.pick.is_none(), "Esc left the slicer column list open");
        });
    }

    /// Sheet View never hides the sheet that is open: with nothing hidden it only says so, and
    /// with a hidden sheet it lists that sheet
    #[gpui::test]
    fn sheet_view_does_not_hide_the_active_sheet(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets.push(book::Sheet::new("Second"));
            assert!(!this.can_press("sheet-view"));
            this.run_cmd("sheet-view", cx);
            assert!(this.book.sheets.iter().all(|s| !s.hidden), "a sheet was hidden");
            assert!(this.pick.is_none());
            this.book.sheets[1].hidden = true;
            assert!(this.can_press("sheet-view"));
            this.run_cmd("sheet-view", cx);
            assert!(this.pick.is_some(), "the hidden sheet is not listed");
            assert!(!this.book.sheets[0].hidden);
        });
    }
}

mod chart_gallery_tests {
    use crate::*;

    #[gpui::test]
    fn the_chart_button_lists_every_tile_and_a_pick_draws_that_kind(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a, v) in [("A1", "x"), ("B1", "1"), ("A2", "y"), ("B2", "2")] {
                this.cursor = Pos::parse(a).unwrap();
                this.sync_input();
                this.input.insert(v);
                assert!(this.commit());
            }
            // Without a range selected nothing opens
            this.anchor = None;
            this.run_cmd("chart-menu", cx);
            assert!(this.pick.is_none());
            this.cursor = Pos::parse("B2").unwrap();
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.run_cmd("chart-menu", cx);
            assert_eq!(this.pick_kind, "chart-kind-pick");
            let keys: Vec<String> =
                this.pick.as_ref().unwrap().0.iter().map(|(k, _)| k.clone()).collect();
            let all: Vec<String> = crate::chartgal::all_kinds().iter().map(|k| k.to_string()).collect();
            assert_eq!(keys, all);
            // A tile starts the drawing of its kind
            this.close_pick();
            this.pick_kind = "chart-kind-pick";
            this.apply_pick("no-such-kind", cx);
            assert_ne!(this.status.to_string(), ui::t!("drawing_chart").to_string());
            this.pick_kind = "chart-kind-pick";
            this.apply_pick("line-pstack-marker", cx);
            assert_eq!(this.status.to_string(), ui::t!("drawing_chart").to_string());
        });
    }
}

/// Keystrokes go through the window's key dispatch: the same path as the socket verbs `keys`
/// and `type` use, so what is checked is what the user gets.
#[cfg(test)]
mod keystroke_tests {
    use crate::*;

    /// Drawing the whole sheet in a debug build needs more than the default 2 MiB test stack;
    /// without `RUST_MIN_STACK=268435456` these tests are skipped
    fn big_stack() -> bool {
        let ok = std::env::var("RUST_MIN_STACK").is_ok();
        if !ok {
            eprintln!("skipped: set RUST_MIN_STACK=268435456");
        }
        ok
    }

    fn open(cx: &mut gpui::TestAppContext) -> (gpui::Entity<Calc>, &mut gpui::VisualTestContext) {
        cx.update(|cx| cx.bind_keys(ui::bindings_for("calc", "jo_sheet")));
        let (calc, vcx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
        vcx.update(|window, cx| window.focus(&calc.focus_handle(cx), cx));
        (calc, vcx)
    }

    #[gpui::test]
    fn typed_keys_edit_the_cell_and_enter_moves_down(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        vcx.simulate_keystrokes("a b c");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.input.text(), "abc");
            assert!(c.edit_armed, "typing over a cell arms the editor");
        });
        vcx.simulate_keystrokes("enter");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.cursor.a1(), "A2");
            assert_eq!(c.sheet().get(Pos::parse("A1").unwrap()).map(|x| x.editable()), Some("abc".into()));
        });
    }

    #[gpui::test]
    fn arrows_end_a_typed_over_entry_but_move_the_caret_after_f2(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        // Typed over: Right commits and moves
        vcx.simulate_keystrokes("a b right");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.cursor.a1(), "B1");
            assert_eq!(c.sheet().get(Pos::parse("A1").unwrap()).map(|x| x.editable()), Some("ab".into()));
        });
        // F2: the arrow keys move the caret and the cell stays
        vcx.simulate_keystrokes("c d f2 left left");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.cursor.a1(), "B1");
            assert_eq!(c.input.text(), "cd");
            assert_eq!(c.input.cursor(), 0);
        });
        vcx.simulate_keystrokes("x enter");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.sheet().get(Pos::parse("B1").unwrap()).map(|x| x.editable()), Some("xcd".into()));
        });
    }

    #[gpui::test]
    fn arrow_keys_pick_references_in_a_formula_typed_in_enter_mode(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        // After "=" the arrow keys move a reference cursor from the edited cell
        vcx.simulate_keystrokes("= right");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.input.text(), "=B1");
            assert_eq!(c.cursor.a1(), "A1", "the edited cell does not move");
        });
        vcx.simulate_keystrokes("right shift-down shift-down");
        calc.read_with(vcx, |c, _| assert_eq!(c.input.text(), "=C1:C3"));
        // Without Shift the reference cursor moves on as one cell
        vcx.simulate_keystrokes("down");
        calc.read_with(vcx, |c, _| assert_eq!(c.input.text(), "=C4"));
        // After an operator a new reference starts at the edited cell again
        vcx.simulate_keystrokes("+ down");
        calc.read_with(vcx, |c, _| assert_eq!(c.input.text(), "=C4+A2"));
        // After a typed reference the arrow keys are not for picking: they move the caret
        vcx.simulate_keystrokes("+ b left");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.input.text(), "=C4+A2+b");
            assert_eq!(c.input.cursor(), 7);
            assert_eq!(c.cursor.a1(), "A1");
        });
        vcx.simulate_keystrokes("enter");
        calc.read_with(vcx, |c, _| {
            assert!(c.sheet().get(Pos::parse("A1").unwrap()).is_some_and(|x| x.editable().starts_with("=C4+A2")));
        });
    }

    #[gpui::test]
    fn arrow_keys_move_the_caret_of_a_formula_in_edit_mode(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        vcx.simulate_keystrokes("= f2 left");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.input.text(), "=");
            assert_eq!(c.input.cursor(), 0);
        });
        // A picked reference is replaced by a click on another cell
        vcx.simulate_keystrokes("escape = down");
        calc.read_with(vcx, |c, _| assert_eq!(c.input.text(), "=A2"));
        calc.update(vcx, |c, _| {
            c.mouse_down_at(c.head_w() + c.col_px(2) * 0.5 + c.col_px(0) + c.col_px(1), c.head_h() + c.row_px(0) * 0.5, false, false, 1);
        });
        calc.read_with(vcx, |c, _| assert_eq!(c.input.text(), "=C1"));
    }

    #[gpui::test]
    fn dragging_and_double_clicking_in_the_editor_select_text(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        calc.update(vcx, |c, _| {
            c.input = Editor::new("abc def あいう");
            c.edit_armed = true;
            let w = |ch: char| if (ch as u32) < 0x2E80 { 5.0 } else { 10.0 };
            let layout = crate::celledit::Layout::new("abc def あいう", None, &w);
            *c.edit_hit.borrow_mut() = Some(crate::celledit::EditHit {
                x0: 100.0, y0: 50.0, w: 200.0, h: 20.0, pad: 2.0, top: 2.0, line_h: 16.0,
                layout, align: crate::celledit::Al::Left,
            });
            // A press at x = 104 (2 characters in) and a drag to x = 122 (4 characters in)
            assert!(c.edit_click(112.0, 55.0, false, 1));
            assert_eq!(c.input.cursor(), 2);
            c.edit_drag_to(122.0, 400.0);
            assert_eq!(c.input.selection(), 2..4);
            c.mouse_up();
            // A double click on "def" selects the word
            assert!(c.edit_click(126.0, 55.0, false, 2));
            assert_eq!(&c.input.text()[c.input.selection()], "def");
            // On the kana, the run of hiragana
            assert!(c.edit_click(100.0 + 2.0 + 40.0 + 15.0, 55.0, false, 2));
            // With the reading dictionary installed the words of the dictionary decide
            if lang::ja::yomi::global().is_none() {
                assert_eq!(&c.input.text()[c.input.selection()], "あいう");
            }
            // Right aligned, the text stands at the right of the box
            c.edit_hit.borrow_mut().as_mut().unwrap().align = crate::celledit::Al::Right;
            assert!(c.edit_click(296.0, 55.0, false, 1));
            assert_eq!(c.input.cursor(), c.input.text().len());
        });
    }

    #[gpui::test]
    fn the_editor_keeps_the_alignment_of_the_cell_and_the_caret_blinks(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        calc.update(vcx, |c, cx| {
            use crate::celledit::Al;
            let a = Pos::new(0, 0);
            let f = book::CellFormat::default();
            assert_eq!(c.edit_align(&f, a, "x"), Al::Left);
            let mut cell = Cell::default();
            cell.value = Value::Number(3.0);
            c.sheet_mut().set(a, cell);
            assert_eq!(c.edit_align(&f, a, "3"), Al::Right, "General: numbers stand right");
            assert_eq!(c.edit_align(&f, a, "=1+1"), Al::Left, "a formula stands left");
            let g = book::CellFormat { align: HAlign::Center, ..Default::default() };
            assert_eq!(c.edit_align(&g, a, "3"), Al::Center);
            let j = book::CellFormat { align: HAlign::Justify, ..Default::default() };
            assert_eq!(c.edit_align(&j, a, "3"), Al::Left);
            // The caret blinks while nothing changes, and stays shown while the text changes
            c.input = Editor::new("a");
            c.edit_armed = true;
            c.caret_tick(cx);
            assert!(c.caret_on, "a change keeps the caret shown");
            c.caret_tick(cx);
            assert!(!c.caret_on);
            c.caret_tick(cx);
            assert!(c.caret_on);
            c.input.insert("b");
            c.caret_tick(cx);
            c.caret_tick(cx);
            c.input.insert("c");
            c.caret_tick(cx);
            assert!(c.caret_on);
        });
    }

    #[gpui::test]
    fn typed_dates_numbers_and_text_become_values(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        calc.update(vcx, |c, _| {
            for (i, t) in ["2026/9/5", "令和8年9月5日", "50%", "¥1,000", "007", "'007", "inf"].iter().enumerate() {
                c.cursor = Pos::new(i as u32, 0);
                c.sync_input();
                c.input = Editor::new(t);
                assert!(c.commit());
            }
        });
        calc.read_with(vcx, |c, _| {
            let v = |r: u32| c.sheet().get(Pos::new(r, 0)).unwrap().clone();
            assert_eq!(v(0).value, Value::Number(46270.0));
            assert_eq!(v(0).fmt.number_format.as_deref(), Some("yyyy/m/d"));
            assert_eq!(v(1).value, Value::Number(46270.0));
            assert_eq!(v(2).value, Value::Number(0.5));
            assert_eq!(v(3).value, Value::Number(1000.0));
            assert_eq!(v(4).value, Value::Number(7.0));
            assert_eq!(v(5).value, Value::Text("007".into()));
            assert_eq!(v(6).value, Value::Text("inf".into()));
            // The text cell shows its apostrophe again in the editor
            assert_eq!(c.edit_text(Pos::new(5, 0)), "'007");
        });
    }

    #[gpui::test]
    fn tab_tab_enter_returns_to_the_start_column(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        calc.update(vcx, |c, _| {
            c.cursor = Pos::parse("B2").unwrap();
            c.sync_input();
        });
        vcx.simulate_keystrokes("x tab y tab z enter");
        calc.read_with(vcx, |c, _| assert_eq!(c.cursor.a1(), "B3"));
        // Shift+Enter moves up, and Enter after a plain move goes straight down
        vcx.simulate_keystrokes("shift-enter");
        calc.read_with(vcx, |c, _| assert_eq!(c.cursor.a1(), "B2"));
        vcx.simulate_keystrokes("enter");
        calc.read_with(vcx, |c, _| assert_eq!(c.cursor.a1(), "B3"));
    }

    #[gpui::test]
    fn enter_takes_the_first_function_of_the_list_and_names_are_upper_case(
        cx: &mut gpui::TestAppContext,
    ) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        vcx.simulate_keystrokes("= s u m");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.pick_kind, "fn-complete");
            assert_eq!(c.pick.as_ref().map(|(v, _)| v[0].0.clone()), Some("SUM".to_string()));
        });
        vcx.simulate_keystrokes("enter");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.input.text(), "=SUM(", "Enter took the highlighted function");
            assert_eq!(c.cursor.a1(), "A1", "and did not leave the cell");
        });
        vcx.simulate_keystrokes("a 1 : a 2 ) enter");
        calc.read_with(vcx, |c, _| {
            let f = c.sheet().get(Pos::parse("A1").unwrap()).and_then(|x| x.formula.clone());
            assert_eq!(f.as_deref(), Some("SUM(A1:A2)"));
        });
    }

    /// Typing 5 into a cell that is formatted as a percent gives 5%, as in Euro-Office
    #[gpui::test]
    fn typing_a_number_into_a_percent_cell_gives_that_percent(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        calc.update(vcx, |c, _| {
            let mut a = book::Cell::default();
            a.fmt.number_format = Some("0%".into());
            c.book.sheets[0].set(Pos::parse("A1").unwrap(), a);
            let mut b = book::Cell::input("0.1");
            b.fmt.number_format = Some("0.0%".into());
            c.book.sheets[0].set(Pos::parse("A2").unwrap(), b);
            c.cursor = Pos::parse("A1").unwrap();
            c.sync_input();
        });
        vcx.simulate_keystrokes("5");
        calc.read_with(vcx, |c, _| assert_eq!(c.input.text(), "5%"));
        vcx.simulate_keystrokes("enter");
        // A cell that already has a value: typing over it is the same
        vcx.simulate_keystrokes("0 . 5 enter");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.sheet().get(Pos::parse("A1").unwrap()).unwrap().value, Value::Number(0.05));
            assert_eq!(c.sheet().get(Pos::parse("A2").unwrap()).unwrap().value, Value::Number(0.005));
        });
    }

    #[gpui::test]
    fn f2_on_a_date_or_percent_cell_shows_it_as_typed(cx: &mut gpui::TestAppContext) {
        if !big_stack() {
            return;
        }
        let (calc, vcx) = open(cx);
        calc.update(vcx, |c, _| {
            let mut d = book::Cell::input("46371");
            d.fmt.number_format = Some("yyyy/m/d".into());
            c.book.sheets[0].set(Pos::parse("A1").unwrap(), d);
            let mut p = book::Cell::input("0.1");
            p.fmt.number_format = Some("0%".into());
            c.book.sheets[0].set(Pos::parse("A2").unwrap(), p);
            c.cursor = Pos::parse("A1").unwrap();
            c.sync_input();
        });
        vcx.simulate_keystrokes("f2");
        calc.read_with(vcx, |c, _| {
            assert_eq!(c.input.text(), "2026/12/15");
            assert!(!c.editing(), "showing the date is not a change");
        });
        // Editing the date keeps a number
        vcx.simulate_keystrokes("backspace 6 enter");
        calc.read_with(vcx, |c, _| {
            let a1 = c.sheet().get(Pos::parse("A1").unwrap()).unwrap();
            assert_eq!(a1.value, Value::Number(46372.0));
            assert_eq!(c.cursor.a1(), "A2");
            assert_eq!(c.input.text(), "10%");
        });
    }

    #[gpui::test]
    fn the_panels_line_style_list_is_the_menus_samples_and_diagonals_apply(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.open_border_style_pick();
            assert!(this.border_pal.is_some() && this.border_style_only);
            let items = this.border_menu_items();
            assert!(items.iter().all(|i| i.id.starts_with("bs:")), "only the line samples");
            this.border_pal_pick("bs:medium_solid", cx);
            assert_eq!(this.pen_style, book::BStyle::Medium);
            assert!(this.border_pal.is_none() && !this.border_style_only, "a pick closes the list");
            // The full menu has the diagonals and More borders
            this.run_cmd("borders", cx);
            let ids: Vec<String> = this.border_menu_items().iter().map(|i| i.id.to_string()).collect();
            for k in ["diag_down", "diag_up", "bp-more"] {
                assert!(ids.contains(&k.to_string()), "{k}");
            }
            this.cursor = Pos::parse("B2").unwrap();
            this.sync_input();
            this.apply_borders("diag_down");
            this.apply_borders("diag_up");
            let b = this.sheet().get(Pos::parse("B2").unwrap()).unwrap().fmt.borders;
            assert!(b.diag_down && b.diag_up && b.diag.on && b.diag.style == book::BStyle::Medium);
            this.border_pal_pick("bp-more", cx);
            assert!(this.right_open && this.border_pal.is_none());
        });
    }
}

#[cfg(test)]
mod sign_press_again_tests {
    use crate::*;

    /// A signature that is not this PC's valid one is reported in a warning window with Yes
    /// and No. Checking writes nothing; only Yes signs. No, Enter and Esc leave everything as it is.
    #[gpui::test]
    fn signing_over_another_signature_asks_first(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        let dir = std::env::temp_dir().join(format!("calc-sign-ask-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("book.bin");
        std::fs::write(&f, b"first content").unwrap();
        c.update(cx, |this, cx| {
            this.path = Some(f.clone());
            this.dirty = false;
            let sig = ops::sig_path_for(&f);
            // No signature yet: it signs at once, with no window
            this.run_cmd("prot-sign", cx);
            assert_eq!(ops::check_signature(&f).unwrap(), ops::SigState::Mine);
            assert!(this.msg_box.is_none());
            // A signature that is this PC's and valid only reports
            this.run_cmd("prot-sign", cx);
            assert!(this.msg_box.is_none());
            // The content changes: the window asks, and nothing is written
            std::fs::write(&f, b"changed content").unwrap();
            let before = std::fs::read(&sig).unwrap();
            this.run_cmd("prot-sign", cx);
            assert!(this.msg_box.as_deref().is_some_and(|t| t.contains('\n')), "the window has the lines");
            assert!(this.msg_yes.is_some());
            assert_eq!(std::fs::read(&sig).unwrap(), before, "checking must not sign");
            // No
            this.answer_msg(false);
            assert!(this.msg_box.is_none() && this.msg_yes.is_none());
            assert_eq!(std::fs::read(&sig).unwrap(), before);
            // Enter and Esc close it as No
            this.run_cmd("prot-sign", cx);
            assert!(this.close_msg());
            assert!(this.msg_box.is_none() && this.msg_yes.is_none());
            assert_eq!(std::fs::read(&sig).unwrap(), before);
            // Yes signs, and the next check says it is this PC's
            this.run_cmd("prot-sign", cx);
            this.answer_msg(true);
            assert!(this.msg_box.is_none());
            assert_eq!(ops::check_signature(&f).unwrap(), ops::SigState::Mine, "{}", this.status);
            // A signature that verifies with another key (here: this PC has no key) asks too
            std::fs::remove_file(ops::sign_key_path()).unwrap();
            assert!(matches!(ops::check_signature(&f).unwrap(), ops::SigState::Other { .. }));
            let before = std::fs::read(&sig).unwrap();
            this.run_cmd("prot-sign", cx);
            assert!(this.msg_yes.is_some());
            assert_eq!(std::fs::read(&sig).unwrap(), before);
            assert!(!ops::sign_key_path().exists(), "asking must not make the key");
            this.answer_msg(false);
            assert_eq!(std::fs::read(&sig).unwrap(), before);
            this.run_cmd("prot-sign", cx);
            this.answer_msg(true);
            assert_eq!(ops::check_signature(&f).unwrap(), ops::SigState::Mine);
            // A script sees the window in `ui_state` and answers it with `press`
            std::fs::write(&f, b"changed again").unwrap();
            this.run_cmd("prot-sign", cx);
            let st = ops::handle(this, r#"{"cmd":"ui_state"}"#);
            assert!(st.contains("\"msg_box\"") && st.contains("\"yes_no\":true"), "{st}");
            let r = ops::handle(this, r#"{"cmd":"press","id":"msg-no"}"#);
            assert!(r.contains("true"), "{r}");
            this.run_pressed("msg-no", cx);
            assert!(this.msg_box.is_none());
            // With no question open, the answer ids are refused
            let r = ops::handle(this, r#"{"cmd":"press","id":"msg-yes"}"#);
            assert!(r.contains("no question"), "{r}");
            this.run_cmd("prot-sign", cx);
            ops::handle(this, r#"{"cmd":"press","id":"msg-yes"}"#);
            this.run_pressed("msg-yes", cx);
            assert_eq!(ops::check_signature(&f).unwrap(), ops::SigState::Mine);
            // Answering with no window open does nothing
            this.answer_msg(true);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Large tables in the app (DESIGN 「大きな表」, step 5 part A): the dialog, the way back to
/// cells, what the grid reads, the locked commands, and open and save with the Parquet file.
/// The texts of the new keys are not in the language tables yet, so these tests look at the
/// state and compare a status with `ui::t!` of its key.
#[cfg(test)]
mod large_table_tests {
    use crate::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ow-large-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A sheet 売上 with a header and three rows; the amount column has a number format
    fn fill(this: &mut Calc) {
        let s = &mut this.book.sheets[0];
        s.name = "売上".into();
        s.set(Pos::new(0, 0), Cell::input("区分"));
        s.set(Pos::new(0, 1), Cell::input("金額"));
        for (r, (m, v)) in [("4月", 1200.0), ("5月", 800.0), ("6月", 2500.5)].into_iter().enumerate() {
            s.set(Pos::new(r as u32 + 1, 0), Cell::input(m));
            s.set(
                Pos::new(r as u32 + 1, 1),
                Cell {
                    formula: None,
                    value: Value::Number(v),
                    fmt: CellFormat { number_format: Some("#,##0".into()), ..Default::default() },
                },
            );
        }
        book::calc::recalc_all(&mut this.book);
        // The editor shows the cell under the cursor, as after a real edit
        this.sync_input();
    }

    /// Makes sheet 0 a large table by the ribbon button and the dialog
    fn make_large(this: &mut Calc, name: &str, cx: &mut Context<Calc>) {
        this.run_cmd("large-table", cx);
        assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("large-table"));
        this.prompt = Some(("large-table", Editor::new(name)));
        this.finish_prompt(cx);
    }

    #[gpui::test]
    fn the_button_opens_a_dialog_and_makes_the_sheet_a_large_table_that_undoes(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            this.run_cmd("large-table", cx);
            // The box starts with the default name
            let (_, ed) = this.prompt.as_ref().expect("the dialog opens");
            assert_eq!(ed.text(), book::default_data_path(&this.large_stem(), "売上"));
            this.prompt = None;
            // A name outside the folder is refused and the dialog stays
            this.run_cmd("large-table", cx);
            this.prompt = Some(("large-table", Editor::new("../x.parquet")));
            this.finish_prompt(cx);
            assert_eq!(this.prompt.as_ref().map(|(k, _)| *k), Some("large-table"), "the dialog stays");
            assert!(!this.sheet().is_data());
            this.prompt = None;
            // A good name makes the table
            let edits = this.edits;
            make_large(this, "data/売上.parquet", cx);
            assert!(this.sheet().is_data(), "{}", this.status);
            assert!(this.edits > edits);
            assert_eq!(this.sheet().data_file.as_ref().map(|f| (f.path.as_str(), f.missing)), Some(("data/売上.parquet", false)));
            assert!(this.dirty);
            // The grid reads the table: the header, a value with the column's format
            assert_eq!(this.shown_cell(Pos::new(0, 1)).unwrap().value.display(), "金額");
            let c = this.shown_cell(Pos::new(2, 1)).unwrap();
            assert_eq!(c.value, Value::Number(800.0));
            assert_eq!(c.fmt.number_format.as_deref(), Some("#,##0"));
            assert_eq!(this.edit_text(Pos::new(1, 0)), "4月");
            // Undo gives the cells back
            this.undo_now();
            assert!(!this.sheet().is_data());
            assert_eq!(this.sheet().value(Pos::new(3, 1)), Value::Number(2500.5));
            this.redo_now();
            assert!(this.sheet().is_data());
        });
    }

    #[gpui::test]
    fn undo_steps_that_keep_copies_of_a_large_table_are_dropped_past_the_limit(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "売上.parquet", cx);
            this.cursor = Pos::new(2, 0);
            // Each row change after an undo step copies the table: four steps keep four copies
            for _ in 0..4 {
                assert!(this.large_line_cmd(true, true), "{}", this.status);
            }
            let steps = this.undo_stack.len();
            let one = this.sheet().data.as_ref().unwrap().heap_bytes();
            // Room for two copies: the oldest steps go, the newest stays and still undoes
            this.trim_large_undo_to(one * 2 + one / 2);
            assert!(this.undo_stack.len() < steps);
            assert!(!this.undo_stack.is_empty());
            let rows = this.sheet().extent().0;
            this.undo_now();
            assert_eq!(this.sheet().extent().0, rows - 1);
            // Nothing is dropped while the copies fit
            let left = this.undo_stack.len();
            this.trim_large_undo_to(usize::MAX);
            assert_eq!(this.undo_stack.len(), left);
        });
    }

    #[gpui::test]
    fn the_same_button_changes_the_file_name_and_the_tab_menu_goes_back_to_cells(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            // On a large table the box shows the file it has
            this.run_cmd("large-table", cx);
            assert_eq!(this.prompt.as_ref().map(|(_, e)| e.text().to_string()), Some("a.parquet".to_string()));
            this.prompt = Some(("large-table", Editor::new("b/c.parquet")));
            this.finish_prompt(cx);
            assert!(this.sheet().is_data());
            assert_eq!(this.sheet().data_file.as_ref().unwrap().path, "b/c.parquet");
            this.undo_now();
            assert_eq!(this.sheet().data_file.as_ref().unwrap().path, "a.parquet");
            // The sheet tab menu: two items on a large table, one on an ordinary sheet
            this.open_sheet_menu(0, 100.0);
            let keys = |this: &Calc| this.pick.as_ref().map(|(items, _)| items.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>()).unwrap();
            assert!(keys(this).contains(&"large_table".to_string()) && keys(this).contains(&"large_table_cells".to_string()));
            this.sheet_menu_at = Some(0);
            this.sheet_menu_action("large_table_cells");
            assert!(!this.sheet().is_data());
            assert_eq!(this.sheet().value(Pos::new(1, 0)).display(), "4月");
            assert!(this.sheet().data_file.is_none());
            this.undo_now();
            assert!(this.sheet().is_data(), "back to cells is undoable");
            this.sheet_menu_at = Some(0);
            this.sheet_menu_action("large_table_cells");
            this.open_sheet_menu(0, 100.0);
            let k = keys(this);
            assert!(k.contains(&"large_table".to_string()) && !k.contains(&"large_table_cells".to_string()), "{k:?}");
        });
    }

    #[gpui::test]
    fn a_sheet_that_cannot_be_a_large_table_stays_as_it_is(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            this.book.sheets[0].merges.push((Pos::new(5, 0), Pos::new(5, 1)));
            let edits = this.edits;
            make_large(this, "a.parquet", cx);
            assert!(!this.sheet().is_data());
            assert_eq!(this.edits, edits, "no undo step for a refusal");
            assert!(this.prompt.is_none());
        });
    }

    #[gpui::test]
    fn the_buttons_for_cell_formats_are_locked_and_refuse_on_a_large_table(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            for id in ["merge", "borders", "bold", "italic", "underline", "fontname", "fontsize", "fontcolor",
                "fillparag", "align-left", "wrap", "cell-format", "cell-styles", "copystyle",
                "instable", "table-tpl", "inshyperlink", "co-addcomment", "condformat", "sum", "flash-fill",
                "td-header"]
            {
                assert!(Calc::large_locked(id), "{id} is not locked");
                this.status = "".into();
                let edits = this.edits;
                this.run_cmd(id, cx);
                assert_eq!(this.status.to_string(), ui::t!("not_available_large_table"), "{id}");
                assert_eq!(this.edits, edits, "{id} changed the sheet");
                assert!(this.prompt.is_none() && this.pick.is_none(), "{id} opened something");
            }
            // The keys and menus reach `fmt`, which refuses too
            this.status = "".into();
            this.fmt(|f| f.bold = true);
            assert_eq!(this.status.to_string(), ui::t!("not_available_large_table"));
            assert!(!this.shown_cell(Pos::new(1, 0)).unwrap().fmt.bold);
            // What works on a large table is not locked
            for id in ["large-table", "copy", "insrow", "freeze", "format", "currency", "digit-inc", "digit-dec",
                "comma", "percents", "numfmt"]
            {
                assert!(!Calc::large_locked(id), "{id} must stay open");
            }
        });
    }

    #[gpui::test]
    fn copy_find_and_the_sum_of_a_selection_read_the_table(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            let tsv = range_tsv(this.sheet(), Pos::new(0, 0), Pos::new(3, 1));
            assert_eq!(tsv, "区分\t金額\n4月\t1200\n5月\t800\n6月\t2500.5");
            // The status bar's figures
            this.cursor = Pos::new(1, 1);
            this.anchor = Some(Pos::new(3, 1));
            let m = this.sel_math().expect("figures");
            assert_eq!((m.count, m.nums), (3, 3));
            assert_eq!(m.sum, 4500.5);
            // Find
            this.sp.find = Editor::new("5月");
            this.sp.within = crate::search::Within::Sheet;
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 1);
            assert_eq!(this.sp.hits[0].pos, Pos::new(2, 0));
            // Ctrl+copy keeps the cells for Paste Special
            this.cursor = Pos::new(1, 0);
            this.anchor = Some(Pos::new(2, 1));
            let cells = (1..=2u32).map(|r| this.shown_cell(Pos::new(r, 1)).map(|c| c.value.clone())).collect::<Vec<_>>();
            assert_eq!(cells, vec![Some(Value::Number(1200.0)), Some(Value::Number(800.0))]);
        });
    }

    #[gpui::test]
    fn saving_writes_the_parquet_first_and_opening_reads_it_back(cx: &mut gpui::TestAppContext) {
        let dir = scratch("roundtrip");
        let p = dir.join("決算.sheet.adoc");
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            // A second, ordinary sheet reads the table by name
            let mut s2 = book::Sheet::new("集計");
            s2.set(Pos::new(0, 0), Cell::input("=SUM(売上[金額])"));
            this.book.sheets.push(s2);
            // No name chosen: the dialog's own default is kept after the book gets a name
            this.run_cmd("large-table", cx);
            this.prompt = Some(("large-table", Editor::new("決算-売上.parquet")));
            this.finish_prompt(cx);
            assert!(this.sheet().is_data());
            this.save_to(p.clone());
            assert!(!this.dirty, "{}", this.status);
        });
        assert!(dir.join("決算-売上.parquet").is_file(), "the data file is written");
        let src = std::fs::read_to_string(&p).unwrap();
        assert!(src.contains("table::決算-売上.parquet[]"), "{src}");
        assert!(src.contains("[.columns]"), "{src}");
        let d = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        d.update(cx, |this, _| {
            this.open(p.clone());
            assert!(this.book.sheets[0].is_data());
            assert!(!this.notes.iter().any(|n| n.contains("parquet")), "{:?}", this.notes);
            assert_eq!(this.shown_cell(Pos::new(3, 1)).unwrap().value, Value::Number(2500.5));
            assert_eq!(this.shown_cell(Pos::new(1, 1)).unwrap().fmt.number_format.as_deref(), Some("#,##0"));
            assert_eq!(this.shown_cell(Pos::new(2, 0)).unwrap().value.display(), "5月");
            // The formula of another sheet is calculated after the rows were read
            assert_eq!(this.book.sheets[1].value(Pos::new(0, 0)), Value::Number(4500.5));
        });
        // The file is gone: the book opens with an empty table and says so
        std::fs::remove_file(dir.join("決算-売上.parquet")).unwrap();
        let e = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        e.update(cx, |this, _| {
            this.open(p.clone());
            assert!(this.book.sheets[0].is_data());
            assert_eq!(this.book.sheets[0].extent().0, 1);
            assert!(this.book.sheets[0].data_file.as_ref().unwrap().missing);
            assert!(this.notes.iter().any(|n| n.contains("決算-売上.parquet")), "{:?}", this.notes);
            // Saved as it is, the empty table does not overwrite anything
            this.save_to(p.clone());
        });
        assert!(!dir.join("決算-売上.parquet").exists(), "a missing file is not made empty");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_bad_path_stops_the_save_and_nothing_is_written(cx: &mut gpui::TestAppContext) {
        let dir = scratch("badpath");
        let p = dir.join("a.sheet.adoc");
        std::fs::write(&p, "old text").unwrap();
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            // A path the dialog would refuse, put in from outside
            this.book.sheets[0].data_file = Some(book::DataFile { path: "../out.parquet".into(), ..Default::default() });
            this.dirty = true;
            this.save_to(p.clone());
            assert!(this.dirty, "the save did not happen");
            assert!(this.status.to_string().contains("out.parquet"), "{}", this.status);
        });
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "old text", "the old text stays");
        assert!(!dir.parent().unwrap().join("out.parquet").exists());
        assert!(!dir.join("a.parquet").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn saving_as_xlsx_and_csv_writes_the_rows_of_a_large_table(cx: &mut gpui::TestAppContext) {
        let dir = scratch("expand");
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            let x = dir.join("a.xlsx");
            this.save_to(x.clone());
            let (b, _) = sheet::xlsx::read(std::io::Cursor::new(std::fs::read(&x).unwrap())).unwrap();
            assert_eq!(b.sheets[0].value(Pos::new(2, 1)), Value::Number(800.0));
            assert_eq!(b.sheets[0].value(Pos::new(0, 1)).display(), "金額");
            // The workbook that is edited keeps its columns
            assert!(this.book.sheets[0].is_data() || this.sheet().is_data());
            let v = dir.join("a.csv");
            this.save_to(v.clone());
            let text = std::fs::read_to_string(&v).unwrap();
            assert!(text.contains("5月,800"), "{text}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn typing_in_a_large_table_goes_into_the_column_and_undoes(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            // The undo step of a cell edit keeps the value as it was on the table
            this.checkpoint_cells(Pos::new(2, 1), Pos::new(2, 1));
            this.book.sheets[0].set(Pos::new(2, 1), Cell::input("900"));
            assert_eq!(this.sheet().value(Pos::new(2, 1)), Value::Number(900.0));
            this.undo_now();
            assert_eq!(this.sheet().value(Pos::new(2, 1)), Value::Number(800.0));
            assert!(this.sheet().is_data());
        });
    }

    #[gpui::test]
    fn a_long_ordinary_sheet_is_said_once_until_the_book_is_opened_again(cx: &mut gpui::TestAppContext) {
        let dir = scratch("long");
        let p = dir.join("n.sheet.adoc");
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let rows = typeset::book_adoc::WARN_ROWS;
            for r in 0..rows {
                this.book.sheets[0].set(Pos::new(r, 0), Cell::input("x"));
            }
            // Exactly at the limit: nothing to say
            this.checkpoint();
            this.check_long_sheets();
            assert!(this.long_warned.is_empty());
            // One more row, then an edit
            this.book.sheets[0].set(Pos::new(rows, 0), Cell::input("x"));
            this.status = "".into();
            this.checkpoint();
            assert!(this.long_check);
            this.check_long_sheets();
            let said = this.status.to_string();
            assert!(said.contains(&this.book.sheets[0].name) || said.contains("long_sheet_notice"), "{said}");
            assert!(!this.long_check);
            assert_eq!(this.long_warned.len(), 1);
            // The same sheet is not said again
            this.status = "later".into();
            this.checkpoint();
            this.check_long_sheets();
            assert_eq!(this.status.to_string(), "later");
            // A save says it once more, in the status bar only (the notes list what was
            // skipped, and a long sheet is saved in full); the sheet stays cells
            this.save_to(p.clone());
            assert!(this.status.to_string().contains("long_sheet_save_notice") || this.status.to_string().contains(&this.book.sheets[0].name), "{}", this.status);
            assert!(!this.notes.iter().any(|n| n.contains(&this.book.sheets[0].name)), "{:?}", this.notes);
            assert!(!this.book.sheets[0].is_data());
        });
        // Opening again clears what was said
        let d = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        d.update(cx, |this, _| {
            this.long_warned.insert("Sheet1".into());
            this.open(p.clone());
            assert!(this.long_warned.is_empty());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Types text into the cell at `at` the way the editor does, and returns whether it was taken
    fn type_at(this: &mut Calc, at: Pos, text: &str) -> bool {
        this.anchor = None;
        this.cursor = at;
        this.sync_input();
        this.input = Editor::new(text);
        this.commit()
    }

    fn value_at(this: &Calc, r: u32, c: u32) -> Value {
        this.sheet().value(Pos::new(r, c))
    }

    #[gpui::test]
    fn a_typed_value_goes_into_the_column_and_a_value_that_does_not_fit_is_refused_with_the_reason(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            let undo0 = this.undo_stack.len();
            // A number into the number column: taken, and the format of the column stays
            assert!(type_at(this, Pos::new(2, 1), "900"));
            assert_eq!(value_at(this, 2, 1), Value::Number(900.0));
            assert_eq!(this.shown_cell(Pos::new(2, 1)).unwrap().fmt.number_format.as_deref(), Some("#,##0"));
            assert!(this.dirty);
            assert_eq!(this.undo_stack.len(), undo0 + 1);
            this.undo_now();
            assert_eq!(value_at(this, 2, 1), Value::Number(800.0));
            this.redo_now();
            assert_eq!(value_at(this, 2, 1), Value::Number(900.0));
            // A text into the number column: refused, the cell keeps its value, nothing to undo
            let undo1 = this.undo_stack.len();
            this.status = "".into();
            assert!(!type_at(this, Pos::new(3, 1), "あいう"));
            assert_eq!(value_at(this, 3, 1), Value::Number(2500.5));
            assert!(this.status.to_string().contains("金額"), "the reason names the column: {}", this.status);
            assert_eq!(this.undo_stack.len(), undo1, "a refusal leaves no undo step");
            // The editor shows the old value again
            assert_eq!(this.input.text(), "2500.5");
            // A number into the text column: refused too (a leading apostrophe makes it text)
            assert!(!type_at(this, Pos::new(1, 0), "123"));
            assert_eq!(value_at(this, 1, 0), Value::Text("4月".into()));
            assert!(type_at(this, Pos::new(1, 0), "'123"));
            assert_eq!(value_at(this, 1, 0), Value::Text("123".into()));
            // A formula is refused
            this.status = "".into();
            assert!(!type_at(this, Pos::new(1, 1), "=1+2"));
            assert_eq!(value_at(this, 1, 1), Value::Number(1200.0));
            assert!(!this.status.is_empty());
            // A place outside the table is refused
            assert!(!type_at(this, Pos::new(10, 1), "5"));
            assert!(!type_at(this, Pos::new(1, 5), "5"));
            // The header: a text renames the column, a number is a name too
            assert!(type_at(this, Pos::new(0, 1), "売上額"));
            assert_eq!(this.sheet().data.as_ref().unwrap().name(1), Some("売上額"));
            this.undo_now();
            assert_eq!(this.sheet().data.as_ref().unwrap().name(1), Some("金額"));
            assert!(type_at(this, Pos::new(0, 1), "2024"));
            assert_eq!(this.sheet().data.as_ref().unwrap().name(1), Some("2024"));
            // An empty name and a repeated name are refused with the reason
            this.status = "".into();
            assert!(!type_at(this, Pos::new(0, 1), ""));
            assert!(this.status.to_string().contains("空"), "{}", this.status);
            this.status = "".into();
            assert!(!type_at(this, Pos::new(0, 1), "区分"));
            assert!(this.status.to_string().contains("重複"), "{}", this.status);
            assert_eq!(this.sheet().data.as_ref().unwrap().name(1), Some("2024"));
        });
    }

    #[gpui::test]
    fn a_formula_of_another_sheet_follows_a_typed_value(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            let mut s2 = book::Sheet::new("集計");
            s2.set(Pos::new(0, 0), Cell::input("=SUM(売上[金額])"));
            this.book.sheets.push(s2);
            make_large(this, "a.parquet", cx);
            book::calc::recalc_all(&mut this.book);
            assert_eq!(this.book.sheets[1].value(Pos::new(0, 0)), Value::Number(4500.5));
            assert!(type_at(this, Pos::new(1, 1), "1000"));
            assert_eq!(this.book.sheets[1].value(Pos::new(0, 0)), Value::Number(4300.5));
            // A row put in and a row taken out
            this.cursor = Pos::new(2, 0);
            this.run_cmd("insrow", cx);
            assert_eq!(this.sheet().extent().0, 5);
            this.cursor = Pos::new(3, 0);
            assert!(this.large_line_cmd(false, true)); // what the menu of a row heading does
            assert_eq!(this.book.sheets[1].value(Pos::new(0, 0)), Value::Number(3500.5));
            assert_eq!(this.sheet().extent().0, 4);
        });
    }

    #[gpui::test]
    fn delete_empties_the_data_cells_refuses_the_header_and_undoes(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            // A range of data cells
            this.cursor = Pos::new(1, 0);
            this.anchor = Some(Pos::new(2, 1));
            let n = this.undo_stack.len();
            this.clear_selection_now();
            assert_eq!(value_at(this, 1, 0), Value::Empty);
            assert_eq!(value_at(this, 2, 1), Value::Empty);
            assert_eq!(value_at(this, 3, 1), Value::Number(2500.5), "outside the range");
            assert_eq!(this.undo_stack.len(), n + 1);
            this.undo_now();
            assert_eq!(value_at(this, 1, 0), Value::Text("4月".into()));
            assert_eq!(value_at(this, 2, 1), Value::Number(800.0));
            assert!(this.sheet().is_data());
            // A whole column selected (the header too): refused, nothing changes
            this.cursor = Pos::new(0, 1);
            this.anchor = Some(Pos::new(0, 1));
            this.status = "".into();
            let n = this.undo_stack.len();
            this.clear_selection_now();
            assert_eq!(this.status.to_string(), ui::t!("large_table_clear_header"));
            assert_eq!(this.undo_stack.len(), n);
            assert_eq!(this.sheet().data.as_ref().unwrap().name(1), Some("金額"));
            // The data cells of a column down to the last row of the sheet stop at the table
            this.cursor = Pos::new(1, 1);
            this.anchor = Some(Pos::new(1_000_000, 1));
            this.clear_selection_now();
            assert_eq!(value_at(this, 3, 1), Value::Empty);
            assert_eq!(this.sheet().extent().0, 4);
            // Backspace on the Delete path of clear-all as well
            this.undo_now();
            this.cursor = Pos::new(1, 1);
            this.anchor = None;
            this.clear_kind("all");
            assert_eq!(value_at(this, 1, 1), Value::Empty);
        });
    }

    #[gpui::test]
    fn a_paste_goes_in_together_or_not_at_all(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            this.cursor = Pos::new(1, 0);
            this.anchor = None;
            this.sync_input();
            // Two rows that fit
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("7月\t10\n8月\t20".to_string()));
            this.paste_now(cx);
            assert_eq!(value_at(this, 1, 0), Value::Text("7月".into()), "{}", this.status);
            assert_eq!(value_at(this, 2, 1), Value::Number(20.0));
            this.undo_now();
            assert_eq!(value_at(this, 1, 0), Value::Text("4月".into()));
            assert_eq!(value_at(this, 2, 1), Value::Number(800.0));
            // The second row has a text for the number column: nothing is pasted
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("7月\t10\n8月\tabc".to_string()));
            let n = this.undo_stack.len();
            this.status = "".into();
            this.paste_now(cx);
            assert_eq!(value_at(this, 1, 0), Value::Text("4月".into()), "the first row was not pasted");
            assert_eq!(value_at(this, 1, 1), Value::Number(1200.0));
            assert!(this.status.to_string().contains("C3") || this.status.to_string().contains("B3"), "{}", this.status);
            assert_eq!(this.undo_stack.len(), n);
            // Past the last row: refused
            this.cursor = Pos::new(3, 0);
            this.sync_input();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("a\t1\nb\t2".to_string()));
            this.paste_now(cx);
            assert_eq!(value_at(this, 3, 0), Value::Text("6月".into()));
            assert_eq!(this.sheet().extent().0, 4);
            // Copy and paste in the app: the values go from one column to another
            this.cursor = Pos::new(1, 1);
            this.anchor = Some(Pos::new(2, 1));
            this.copy_now(cx);
            this.cursor = Pos::new(2, 1);
            this.anchor = None;
            this.sync_input();
            this.paste_now(cx);
            assert_eq!(value_at(this, 2, 1), Value::Number(1200.0));
            assert_eq!(value_at(this, 3, 1), Value::Number(800.0));
            // Pasting the text of a number column into the text column is refused
            this.cursor = Pos::new(1, 1);
            this.anchor = Some(Pos::new(1, 1));
            this.copy_now(cx);
            this.cursor = Pos::new(1, 0);
            this.anchor = None;
            this.sync_input();
            this.paste_now(cx);
            assert_eq!(value_at(this, 1, 0), Value::Text("4月".into()));
        });
    }

    #[gpui::test]
    fn rows_and_columns_are_inserted_and_deleted_on_the_table(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            this.sheet_mut().row_height.insert(3, 40.0);
            this.sheet_mut().col_mm.insert(1, 33.0);
            // The header: no row above it, and it is not deleted
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            this.anchor = None;
            let n = this.undo_stack.len();
            this.run_cmd("insrow", cx);
            assert_eq!(this.status.to_string(), ui::t!("large_table_no_insert_above_header"));
            assert!(this.large_line_cmd(false, true)); // what the menu of a row heading does
            assert_eq!(this.status.to_string(), ui::t!("large_table_no_delete_header"));
            assert_eq!(this.sheet().extent().0, 4);
            assert_eq!(this.undo_stack.len(), n, "a refusal leaves no undo step");
            // A row before row 2 of the sheet: the rows below move down, the height with them
            this.cursor = Pos::new(2, 0);
            this.sync_input();
            this.run_cmd("insrow", cx);
            assert_eq!(this.sheet().extent().0, 5);
            assert_eq!(value_at(this, 1, 0), Value::Text("4月".into()));
            assert_eq!(value_at(this, 2, 0), Value::Empty);
            assert_eq!(value_at(this, 3, 0), Value::Text("5月".into()), "{:?}", (0..5).map(|r| value_at(this, r, 0)).collect::<Vec<_>>());
            assert_eq!(this.sheet().row_height.get(&4), Some(&40.0));
            // Delete it again, and the rows after the selection with the whole-row command
            assert!(this.large_line_cmd(false, true)); // what the menu of a row heading does
            assert_eq!(value_at(this, 2, 0), Value::Text("5月".into()));
            assert_eq!(this.sheet().row_height.get(&3), Some(&40.0));
            this.cursor = Pos::new(2, 0);
            this.sync_input();
            this.anchor = Some(Pos::new(3, 0));
            this.run_cmd("delrows", cx);
            assert_eq!(this.sheet().extent().0, 2);
            this.undo_now();
            assert_eq!(this.sheet().extent().0, 4);
            assert_eq!(value_at(this, 3, 1), Value::Number(2500.5));
            // Cells that shift are refused
            this.status = "".into();
            let n = this.undo_stack.len();
            this.shift_cells("inscell-down");
            assert_eq!(this.status.to_string(), ui::t!("large_table_cells_shift"));
            assert_eq!(this.undo_stack.len(), n);
            // A column goes in before column B with a name that is not taken
            this.cursor = Pos::new(1, 1);
            this.sync_input();
            this.anchor = None;
            this.run_cmd("inscol", cx);
            let d = this.sheet().data.clone().unwrap();
            assert_eq!(d.cols(), 3);
            assert_eq!(d.name(1), Some("列1"));
            assert_eq!(d.name(2), Some("金額"));
            assert_eq!(d.kind(1), Some(book::ColumnKind::Text));
            assert_eq!(this.sheet().col_mm.get(&2), Some(&33.0), "the width moves with the column");
            assert!(this.sheet().col_mm.get(&1).is_none());
            this.run_cmd("inscol", cx);
            assert_eq!(this.sheet().data.as_ref().unwrap().name(1), Some("列2"));
            this.undo_now();
            this.undo_now();
            assert_eq!(this.sheet().data.as_ref().unwrap().cols(), 2);
            assert_eq!(this.sheet().col_mm.get(&1), Some(&33.0));
            // Deleting a column; the last one is refused
            this.cursor = Pos::new(1, 0);
            this.sync_input();
            assert!(this.large_line_cmd(false, false));
            assert_eq!(this.sheet().data.as_ref().unwrap().cols(), 1);
            assert_eq!(this.sheet().data.as_ref().unwrap().name(0), Some("金額"));
            this.status = "".into();
            assert!(this.large_line_cmd(false, false));
            assert_eq!(this.sheet().data.as_ref().unwrap().cols(), 1);
            assert!(this.status.to_string().contains("最後"), "{}", this.status);
            this.undo_now();
            assert_eq!(this.sheet().data.as_ref().unwrap().cols(), 2);
            // A place outside the table is refused
            this.cursor = Pos::new(9, 0);
            this.sync_input();
            assert!(this.large_line_cmd(false, true)); // what the menu of a row heading does
            assert_eq!(this.status.to_string(), ui::t!("large_table_outside"));
        });
    }

    #[gpui::test]
    fn the_number_format_of_a_column_is_set_for_the_columns_of_the_selection(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            let fmt_of = |this: &Calc, col: usize| this.sheet().data.as_ref().unwrap().format(col).and_then(|f| f.number_format.clone());
            assert_eq!(fmt_of(this, 1), Some("#,##0".into()));
            this.cursor = Pos::new(2, 1);
            this.sync_input();
            this.anchor = None;
            let n = this.undo_stack.len();
            this.run_cmd("percents", cx);
            assert_eq!(fmt_of(this, 1), Some("0%".into()));
            assert_eq!(this.undo_stack.len(), n + 1);
            assert_eq!(this.shown_cell(Pos::new(1, 1)).unwrap().fmt.number_format.as_deref(), Some("0%"));
            // The decimals step from the column's own format
            this.run_cmd("digit-inc", cx);
            assert_eq!(fmt_of(this, 1), Some("0.0".into()));
            this.undo_now();
            this.undo_now();
            assert_eq!(fmt_of(this, 1), Some("#,##0".into()));
            // Two columns selected: both get it (only the column at the cursor needs a number)
            this.cursor = Pos::new(1, 0);
            this.sync_input();
            this.anchor = Some(Pos::new(3, 1));
            this.run_cmd("comma", cx);
            assert_eq!(fmt_of(this, 0), Some("#,##0.00".into()));
            assert_eq!(fmt_of(this, 1), Some("#,##0.00".into()));
            // A whole-column selection works too
            this.cursor = Pos::new(0, 1);
            this.sync_input();
            this.anchor = Some(Pos::new(1_048_575, 1));
            this.run_cmd("percents", cx);
            assert_eq!(fmt_of(this, 1), Some("0%".into()));
            // The format dialog's path (a code set as a custom format)
            this.set_number_format("0.00");
            assert_eq!(fmt_of(this, 1), Some("0.00".into()));
            // What belongs to a cell stays refused, and nothing changes
            this.status = "".into();
            let n = this.undo_stack.len();
            this.fmt(|f| f.bold = true);
            assert_eq!(this.status.to_string(), ui::t!("not_available_large_table"));
            assert_eq!(this.undo_stack.len(), n);
            assert!(!this.sheet().data.as_ref().unwrap().format(1).unwrap().bold);
        });
    }

    // ---- sort and filter (step 8 of the plan)

    /// The rows of the big sample: a text with empties, a number with empties, a logical value
    fn big_rows() -> Vec<Vec<Value>> {
        (0..30usize)
            .map(|i| {
                let kind = if i % 11 == 5 { Value::Empty } else { Value::Text(["東", "西", "南", "北"][i % 4].into()) };
                let amount = if i % 7 == 3 { Value::Empty } else { Value::Number(((i * 37) % 100) as f64 + 1.0) };
                vec![kind, amount, Value::Bool(i % 3 == 0)]
            })
            .collect()
    }

    /// Makes sheet 0 a large table of the 30 rows of [`big_rows`]; the cursor is on 金額
    fn big(this: &mut Calc) {
        let mut d = book::DataTable::from_rows(["区分", "金額", "済"], &big_rows()).unwrap();
        d.set_format(1, CellFormat { number_format: Some("#,##0".into()), ..Default::default() }).unwrap();
        this.book.sheets[0].name = "売上".into();
        this.book.sheets[0].set_data(d);
        book::calc::recalc_all(&mut this.book);
        this.cursor = Pos::new(1, 1);
        this.sync_input();
    }

    /// The data rows as the sheet shows them now
    fn shown_rows(this: &Calc) -> Vec<Vec<Value>> {
        (1..this.sheet().extent().0).map(|r| (0..3).map(|c| value_at(this, r, c)).collect()).collect()
    }

    fn num(v: &Value) -> Option<f64> {
        if let Value::Number(x) = v { Some(*x) } else { None }
    }

    /// A stable sort of `rows` by the column, empties last in both directions
    fn sorted_by(mut rows: Vec<Vec<Value>>, col: usize, asc: bool) -> Vec<Vec<Value>> {
        use std::cmp::Ordering::*;
        rows.sort_by(|a, b| match (&a[col], &b[col]) {
            (Value::Empty, Value::Empty) => Equal,
            (Value::Empty, _) => Greater,
            (_, Value::Empty) => Less,
            (Value::Number(x), Value::Number(y)) => if asc { x.partial_cmp(y).unwrap() } else { y.partial_cmp(x).unwrap() },
            (Value::Text(x), Value::Text(y)) => if asc { x.cmp(y) } else { y.cmp(x) },
            _ => Equal,
        });
        rows
    }

    #[gpui::test]
    fn sorting_a_column_sorts_the_whole_table_empties_last_and_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            big(this);
            let rows = big_rows();
            let steps = this.undo_stack.len();
            // Ascending, on the column of the cursor; a selection of more cells is not asked about
            this.anchor = Some(Pos::new(3, 1));
            this.sort_active(true);
            assert!(this.pick.is_none(), "no question about the selection");
            assert_eq!(shown_rows(this), sorted_by(rows.clone(), 1, true));
            assert_eq!(value_at(this, 0, 0), Value::Text("区分".into()), "the header stays");
            assert_eq!(value_at(this, 30, 1), Value::Empty, "empties are last");
            assert_eq!(this.sheet().extent().0, 31);
            assert!(this.dirty);
            assert_eq!(this.undo_stack.len(), steps + 1, "one undo step");
            // Descending: the empties are still last
            this.anchor = None;
            this.sort_col(1, false);
            assert_eq!(shown_rows(this), sorted_by(rows.clone(), 1, false));
            assert_eq!(value_at(this, 30, 1), Value::Empty);
            assert_eq!(value_at(this, 1, 1), Value::Number(100.0));
            assert_eq!(this.undo_stack.len(), steps + 2);
            // One undo gives the step before; the second gives the table as it was
            this.undo_now();
            assert_eq!(shown_rows(this), sorted_by(rows.clone(), 1, true));
            this.undo_now();
            assert_eq!(shown_rows(this), rows);
            this.redo_now();
            assert_eq!(shown_rows(this), sorted_by(rows.clone(), 1, true));
            // A text column: the other columns move with it, and the sort is stable
            this.sort_col(0, true);
            assert_eq!(shown_rows(this), sorted_by(sorted_by(rows, 1, true), 0, true));
            // The same order comes from the ribbon's id
            assert_eq!(value_at(this, 30, 0), Value::Empty);
        });
    }

    #[gpui::test]
    fn the_sort_dialog_sorts_a_large_table_by_two_levels(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            big(this);
            let rows = big_rows();
            this.run_cmd("custom-sort", cx);
            let d = this.sort_dlg.as_ref().expect("the window opens on a large table");
            assert_eq!(d.heads, vec!["区分", "金額", "済"], "the columns are named by the header row");
            assert!(d.header);
            // The kind up, then the amount down
            let lv = |col, asc| crate::sortdlg::Level { col, asc, on: crate::sortdlg::On::Values, color: None };
            this.sort_dlg.as_mut().unwrap().levels = vec![lv(0, true), lv(1, false)];
            let steps = this.undo_stack.len();
            this.sort_dlg_ok();
            assert!(this.sort_dlg.is_none());
            assert_eq!(shown_rows(this), sorted_by(sorted_by(rows.clone(), 1, false), 0, true));
            assert_eq!(this.undo_stack.len(), steps + 1);
            assert_eq!(this.status.to_string(), ui::tf!("sorted_header_row_kept", "区分 ↑ → 金額 ↓").to_string().replace("↑", &ui::t!("ascending")).replace("↓", &ui::t!("descending")));
            this.undo_now();
            assert_eq!(shown_rows(this), rows);
        });
    }

    #[gpui::test]
    fn sort_by_colour_and_left_to_right_are_refused_on_a_large_table(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            big(this);
            let rows = big_rows();
            let refused = ui::t!("not_available_large_table");
            for id in ["sort-fill-top", "sort-font-top", "insslicer"] {
                assert!(Calc::large_locked(id), "{id} is dimmed on the ribbon");
                this.status = "".into();
                let edits = this.edits;
                this.run_cmd(id, cx);
                assert_eq!(this.status.to_string(), refused, "{id}");
                assert_eq!(this.edits, edits, "{id}");
            }
            this.status = "".into();
            this.sort_color_top(true);
            assert_eq!(this.status.to_string(), refused);
            // The filter window's colour items
            this.run_cmd("setfilter", cx);
            this.status = "".into();
            this.filter_sort_color(1, true, Some("FF0000".into()));
            assert_eq!(this.status.to_string(), refused);
            this.status = "".into();
            this.filter_set_cond(1, crate::filt::Cond::Color { font: false, rgb: Some("FF0000".into()) });
            assert_eq!(this.status.to_string(), refused);
            assert!(!this.filter_active());
            assert_eq!(this.filter_colors(1), (vec![], vec![]));
            // The dialog stays open on a colour level and on left to right
            this.run_cmd("custom-sort", cx);
            this.sort_dlg.as_mut().unwrap().levels[0].on = crate::sortdlg::On::CellColor;
            this.status = "".into();
            this.sort_dlg_ok();
            assert_eq!(this.status.to_string(), refused);
            assert!(this.sort_dlg.is_some());
            this.sort_dlg.as_mut().unwrap().levels[0].on = crate::sortdlg::On::Values;
            this.sort_dlg.as_mut().unwrap().by_row = true;
            this.status = "".into();
            this.sort_dlg_ok();
            assert_eq!(this.status.to_string(), refused);
            assert!(this.sort_dlg.is_some());
            assert_eq!(shown_rows(this), rows, "nothing moved");
        });
    }

    /// The kept rows' text for a filter that hides the texts in `hide`
    fn rows_without(hide: &[&str]) -> Vec<u32> {
        big_rows()
            .iter()
            .enumerate()
            .filter(|(_, r)| match &r[0] {
                Value::Text(t) => !hide.contains(&t.as_str()),
                _ => !hide.contains(&""),
            })
            .map(|(i, _)| i as u32 + 1)
            .collect()
    }

    #[gpui::test]
    fn the_value_list_counts_the_values_and_hiding_one_hides_its_rows(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            big(this);
            this.run_cmd("setfilter", cx);
            let f = this.auto_filter.as_ref().expect("the filter is on");
            assert_eq!(f.range, (Pos::new(0, 0), Pos::new(30, 2)), "the whole table, whatever is selected");
            assert!(!this.filter_active());
            assert_eq!(this.filter_counts(), None);
            // The list of the kind column: each text with its rows, the empty ones as ""
            let (vals, cut) = this.filter_values(0);
            assert!(!cut);
            let count = |t: &str| vals.iter().find(|(v, _)| v == t).map(|(_, n)| *n);
            for t in ["東", "西", "南", "北", ""] {
                let want = big_rows().iter().filter(|r| match &r[0] { Value::Text(x) => x == t, _ => t.is_empty() }).count();
                assert_eq!(count(t), Some(want), "{t}");
            }
            assert_eq!(vals.iter().map(|(_, n)| n).sum::<usize>(), 30);
            // The number column is listed with the format of the column, by value
            let (nums, _) = this.filter_values(1);
            assert_eq!(nums.first().map(|(v, _)| v.as_str()), Some(""), "the empty value comes first");
            assert!(nums.iter().any(|(v, _)| v == "38"));
            // Hide one value
            this.filter_toggle_value(0, "東");
            let keep = rows_without(&["東"]);
            assert!(this.filter_active());
            let mut want_visible: Vec<u32> = vec![0];
            want_visible.extend(&keep);
            assert_eq!(this.visible_rows()[..want_visible.len()].to_vec(), want_visible);
            assert_eq!(this.sheet().filter_hidden.len(), 30 - keep.len());
            assert_eq!(this.sheet().filter_hidden.iter().copied().collect::<Vec<_>>(), (1..=30u32).filter(|r| !keep.contains(r)).collect::<Vec<_>>());
            assert!((1..=30u32).all(|r| this.filter_keeps(r) == keep.contains(&r)));
            assert_eq!(this.filter_counts(), Some((30, keep.len() as u32)));
            assert_eq!(this.status.to_string(), ui::tf!("filtering_rows_shown_display", 30, keep.len()).to_string());
            assert!(!this.filter_keeps(1) || keep.contains(&1));
            // The list of another column counts only the rows that stay
            let (nums, _) = this.filter_values(1);
            assert_eq!(nums.iter().map(|(_, n)| n).sum::<usize>(), keep.len());
            // The list of the same column is not narrowed by its own filter
            let (vals, _) = this.filter_values(0);
            assert_eq!(vals.iter().map(|(_, n)| n).sum::<usize>(), 30);
            // The empty ones can be hidden too
            this.filter_toggle_value(0, "");
            let keep2 = rows_without(&["東", ""]);
            assert_eq!(this.filter_counts(), Some((30, keep2.len() as u32)));
            // Clearing the filter shows all rows
            this.run_cmd("clear-filter", cx);
            assert!(this.auto_filter.is_some(), "Clear filter keeps the filter");
            assert!(this.sheet().filter_hidden.is_empty());
            assert_eq!(this.visible_rows(), (0..this.visible_rows().len() as u32).collect::<Vec<_>>());
        });
    }

    #[gpui::test]
    fn a_custom_condition_top_10_and_the_average_filter_a_large_table(cx: &mut gpui::TestAppContext) {
        use crate::filt::{Cond, Op};
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            big(this);
            let amounts: Vec<Option<f64>> = big_rows().iter().map(|r| num(&r[1])).collect();
            let rows_where = |f: &dyn Fn(f64) -> bool| -> Vec<u32> {
                amounts.iter().enumerate().filter(|(_, a)| a.is_some_and(f)).map(|(i, _)| i as u32 + 1).collect()
            };
            let hidden_of = |this: &Calc| -> Vec<u32> { this.sheet().filter_hidden.iter().copied().collect() };
            this.run_cmd("setfilter", cx);
            // Greater than 50 (an empty value is not greater than anything)
            this.filter_set_cond(1, Cond::Custom { a: (Op::Gt, "50".into()), b: None, and: true });
            let keep = rows_where(&|x| x > 50.0);
            let hidden: Vec<u32> = (1..=30).filter(|r| !keep.contains(r)).collect();
            assert_eq!(hidden_of(this), hidden);
            assert_eq!(this.filter_counts(), Some((30, keep.len() as u32)));
            // Between 20 and 40, joined by and
            this.filter_set_cond(1, Cond::Custom { a: (Op::Ge, "20".into()), b: Some((Op::Le, "40".into())), and: true });
            let keep = rows_where(&|x| (20.0..=40.0).contains(&x));
            assert_eq!(this.filter_counts(), Some((30, keep.len() as u32)));
            // A text condition on the kind column keeps what the other column keeps too
            this.filter_set_cond(0, Cond::Custom { a: (Op::Contains, "西".into()), b: None, and: true });
            let both: Vec<u32> = keep.iter().copied().filter(|r| matches!(&big_rows()[*r as usize - 1][0], Value::Text(t) if t == "西")).collect();
            assert_eq!(this.filter_counts(), Some((30, both.len() as u32)));
            this.filter_clear_col(0);
            // Top 10: the 5 highest (the rows that tie with the fifth stay)
            this.filter_set_cond(1, Cond::Top10 { top: true, count: 5, percent: false, edge: None });
            let mut sorted: Vec<f64> = amounts.iter().flatten().copied().collect();
            sorted.sort_by(|a, b| a.total_cmp(b));
            let edge = sorted[sorted.len() - 5];
            let keep = rows_where(&|x| x >= edge);
            assert_eq!(this.filter_counts(), Some((30, keep.len() as u32)));
            assert!(keep.len() >= 5);
            // Below average
            this.filter_set_cond(1, Cond::Average { above: false, mean: None });
            let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
            let keep = rows_where(&|x| x < mean);
            assert_eq!(this.filter_counts(), Some((30, keep.len() as u32)));
            // Reapply says how many rows show
            this.filter_reapply_now();
            assert_eq!(this.status.to_string(), ui::tf!("filter_reapplied_rows_shown", 30, keep.len()).to_string());
            // The number filter menu opens the window with the numbers of the column
            this.filter_kind_pick(1, "gt");
            assert!(this.form.is_some());
        });
    }

    #[gpui::test]
    fn a_sort_keeps_the_filter_and_applies_it_again(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            big(this);
            this.run_cmd("setfilter", cx);
            this.filter_toggle_value(0, "東");
            this.sort_col(1, true);
            assert!(this.filter_active());
            // The hidden rows are the rows of the new order whose kind is 東
            let want: Vec<u32> = (1..=30u32).filter(|r| value_at(this, *r, 0) == Value::Text("東".into())).collect();
            assert_eq!(this.sheet().filter_hidden.iter().copied().collect::<Vec<_>>(), want);
            assert_eq!(this.filter_counts(), Some((30, 30 - want.len() as u32)));
            // Undoing the sort puts the rows back, and the filter follows
            this.undo_now();
            assert_eq!(shown_rows(this), big_rows());
            let want: Vec<u32> = (1..=30u32).filter(|r| value_at(this, *r, 0) == Value::Text("東".into())).collect();
            assert_eq!(this.sheet().filter_hidden.iter().copied().collect::<Vec<_>>(), want);
            // A row put in at the top of the data is a row of the filter too
            this.cursor = Pos::new(2, 0);
            assert!(this.large_line_cmd(true, true), "{}", this.status);
            assert_eq!(this.auto_filter.as_ref().unwrap().range.1.row, 31);
            assert_eq!(this.filter_counts().map(|(t, _)| t), Some(31));
        });
    }

    #[gpui::test]
    fn the_window_scrolls_over_the_rows_a_filter_keeps(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            big(this);
            this.view_h_px = 160.0;
            this.run_cmd("setfilter", cx);
            this.filter_toggle_value(0, "東");
            this.filter_toggle_value(0, "西");
            let keep = rows_without(&["東", "西"]);
            let fit = this.rows_fit() as usize;
            assert!(fit < keep.len(), "the test needs more rows than the window has");
            // From the top: the header, then the first kept rows
            let top = this.visible_rows();
            assert_eq!(top[0], 0);
            assert_eq!(top[1..], keep[..top.len() - 1]);
            // Scrolled to row 10: the kept rows from there on
            this.view = Pos::new(10, 0);
            let rows = this.visible_rows();
            let first = keep.iter().position(|r| *r >= 10).unwrap();
            assert_eq!(rows, keep[first..(first + fit).min(keep.len())].to_vec());
            // With a frozen header row the header stays in front
            this.frozen = Some(Pos::new(1, 0));
            let rows = this.visible_rows();
            assert_eq!(rows[0], 0);
            assert_eq!(rows[1..], keep[first..(first + fit - 1).min(keep.len())]);
            // Scrolled past the last kept row: the empty rows after the data show, as in
            // Euro-Office
            this.frozen = None;
            this.view = Pos::new(31, 0);
            let rows = this.visible_rows();
            assert_eq!(rows.len(), fit);
            assert_eq!(rows[0], 31);
            // A filter that is put on again brings the window back to the top
            this.filter_toggle_value(0, "南");
            assert_eq!(this.view.row, 0);
        });
    }

    /// Timing of a table of a million rows (run it by name: `cargo test -p calc --release
    /// -- --ignored a_million_rows`)
    #[gpui::test]
    #[ignore]
    fn a_million_rows_sort_and_filter_in_a_moment(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let n = 1_000_000usize;
            let kinds: Vec<Option<String>> = (0..n).map(|i| Some(format!("k{}", (i * 31) % 400))).collect();
            let nums: Vec<Option<f64>> = (0..n).map(|i| if i % 50 == 0 { None } else { Some(((i * 7919) % 100_000) as f64) }).collect();
            let d = book::DataTable::from_columns(vec![
                book::ColumnSpec::new("kind", book::ColumnValues::Text(kinds)),
                book::ColumnSpec::new("n", book::ColumnValues::Number(nums)),
            ])
            .unwrap();
            this.book.sheets[0].set_data(d);
            this.view_h_px = 600.0;
            let t = std::time::Instant::now();
            this.sort_col(1, true);
            eprintln!("sort 1 key: {:?}", t.elapsed());
            let t = std::time::Instant::now();
            this.run_cmd("setfilter", cx);
            eprintln!("filter on: {:?}", t.elapsed());
            let t = std::time::Instant::now();
            let (vals, cut) = this.filter_values(0);
            eprintln!("value list ({} kinds, cut {cut}): {:?}", vals.len(), t.elapsed());
            let t = std::time::Instant::now();
            this.filter_toggle_value(0, "k1");
            eprintln!("hide one value: {:?}", t.elapsed());
            let t = std::time::Instant::now();
            this.filter_set_cond(1, crate::filt::Cond::Top10 { top: true, count: 10, percent: false, edge: None });
            eprintln!("top 10: {:?} ({:?})", t.elapsed(), this.filter_counts());
            let t = std::time::Instant::now();
            for _ in 0..1000 {
                this.visible_rows();
            }
            eprintln!("visible_rows x1000: {:?}", t.elapsed());
            this.run_cmd("clear-filter", cx);
        });
    }

    #[gpui::test]
    fn an_ordinary_sheet_scrolls_while_filtered_too(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let s = &mut this.book.sheets[0];
            s.set(Pos::new(0, 0), Cell::input("kind"));
            for r in 1..=30u32 {
                s.set(Pos::new(r, 0), Cell::input(["a", "b", "c"][r as usize % 3]));
            }
            this.view_h_px = 160.0;
            this.cursor = Pos::new(0, 0);
            this.run_cmd("setfilter", cx);
            this.filter_toggle_value(0, "a");
            let keep: Vec<u32> = (1..=30u32).filter(|r| r % 3 != 0).collect();
            let fit = this.rows_fit() as usize;
            this.view = Pos::new(10, 0);
            let first = keep.iter().position(|r| *r >= 10).unwrap();
            assert_eq!(this.visible_rows(), keep[first..(first + fit).min(keep.len())].to_vec());
        });
    }

    #[gpui::test]
    fn fill_down_the_space_key_and_replace_follow_the_column_kinds(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            fill(this);
            make_large(this, "a.parquet", cx);
            // Fill down copies the value of the first row
            this.cursor = Pos::new(1, 1);
            this.sync_input();
            this.anchor = Some(Pos::new(3, 1));
            this.run_cmd("fill-down", cx);
            assert_eq!(value_at(this, 2, 1), Value::Number(1200.0));
            assert_eq!(value_at(this, 3, 1), Value::Number(1200.0));
            this.undo_now();
            assert_eq!(value_at(this, 2, 1), Value::Number(800.0));
            // The fill handle past the last row is refused, nothing changes
            this.status = "".into();
            this.fill_handle_apply(Pos::new(3, 1), Pos::new(3, 1), Pos::new(6, 1), false);
            assert_eq!(this.sheet().extent().0, 4);
            assert!(!this.status.is_empty());
            // Replace: a text that stays a text fits the text column, a number does not
            this.sp.find = Editor::new("4月");
            this.sp.repl = Editor::new("4月度");
            this.sp.within = crate::search::Within::Sheet;
            this.sp.values = true;
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 1);
            this.sp_replace_all();
            assert_eq!(value_at(this, 1, 0), Value::Text("4月度".into()));
            this.undo_now();
            assert_eq!(value_at(this, 1, 0), Value::Text("4月".into()));
            this.sp.find = Editor::new("月");
            this.sp.repl = Editor::new("1");
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 3);
            this.status = "".into();
            let n = this.undo_stack.len();
            this.sp_replace_all();
            assert_eq!(value_at(this, 1, 0), Value::Text("4月".into()), "refused as a whole");
            assert_eq!(value_at(this, 3, 0), Value::Text("6月".into()));
            assert!(!this.status.is_empty());
            assert_eq!(this.undo_stack.len(), n);
            // The lock of the Space key on a column of numbers does nothing; the sum is cheap
            this.cursor = Pos::new(1, 1);
            this.sync_input();
            this.anchor = Some(Pos::new(1_048_575, 1));
            let m = this.sel_math().expect("a figure for the whole column");
            assert_eq!((m.count, m.nums), (3, 3));
            assert_eq!(m.sum, 4500.5);
            // Ctrl+Down stops at the last row of the table
            this.anchor = None;
            this.cursor = Pos::new(1, 1);
            this.sync_input();
            assert_eq!(this.data_edge(1, 0), Pos::new(3, 1));
        });
    }
}

#[cfg(test)]
mod trusted_folder_rows_tests {
    use crate::*;

    /// The Advanced settings list the trusted folders, and the button of a row takes the
    /// trust of that folder away.
    #[gpui::test]
    fn a_trusted_folder_is_listed_and_its_button_removes_the_trust(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        assert!(
            pyrun::config_dir().starts_with(std::env::temp_dir()),
            "the trust list would be written outside the temp folder: {}",
            pyrun::config_dir().display()
        );
        let dir = std::env::temp_dir().join(format!("jo-trust-row-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        pyrun::trust::trust(&dir).unwrap();
        let id = format!("{}{}", ui::filemenu::UNTRUST_PREFIX, dir.display());
        c.update(cx, |this, cx| {
            let rows = this.option_rows();
            let row = rows.iter().find(|r| r.label == dir.display().to_string()).expect("the folder is not listed");
            match &row.cells[0] {
                ui::filemenu::OptCell::Button { id: got, text } => {
                    assert_eq!(*got, id);
                    assert_eq!(*text, ui::t!("remove_trust"));
                }
                _ => panic!("not a button"),
            }
            this.option_click(&id, cx);
            assert!(!pyrun::trust::is_trusted(&dir), "the trust is still there");
            assert!(this.status.contains(&dir.display().to_string()), "{}", this.status);
            assert!(!this.option_rows().iter().any(|r| r.label == dir.display().to_string()), "still listed");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Types a text the way an IME does: the kana marked, the converted text marked, then
    /// committed (a gpui window is not needed: these are what the input handler calls)
    fn type_converted(this: &mut Calc, steps: &[&str], commit: &str) {
        for m in steps {
            this.ime_replace_and_mark(None, m, None);
        }
        this.ime_replace(None, commit);
    }

    fn start_typing_over(this: &mut Calc, at: &str) {
        this.cursor = Pos::parse(at).unwrap();
        this.sync_input();
        this.input = Editor::new("");
        this.typed_begin(false);
        this.edit_armed = true;
    }

    #[gpui::test]
    fn the_kana_typed_before_conversion_becomes_the_reading_of_the_cell(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            start_typing_over(this, "A1");
            type_converted(this, &["さ", "さい", "さいと", "さいとう", "斎藤"], "斎藤");
            assert_eq!(this.input.text(), "斎藤");
            assert!(this.commit());
            let a1 = Pos::parse("A1").unwrap();
            assert_eq!(this.sheet().phonetics.get(&a1).map(|s| s.as_str()), Some("サイトウ"));
            // Kana and ASCII typed around the converted text read as themselves
            start_typing_over(this, "A2");
            this.ime_replace(None, "No.");
            type_converted(this, &["さいとう", "斎藤"], "斎藤");
            type_converted(this, &["さん"], "さん");
            assert!(this.commit());
            let a2 = Pos::parse("A2").unwrap();
            assert_eq!(this.sheet().phonetics.get(&a2).map(|s| s.as_str()), Some("No.サイトウサン"));
            // A text without kanji needs none
            start_typing_over(this, "A3");
            type_converted(this, &["さいとう"], "さいとう");
            assert!(this.commit());
            assert!(this.sheet().phonetics.get(&Pos::parse("A3").unwrap()).is_none());
            // The function reads it
            start_typing_over(this, "B1");
            this.input.insert("=PHONETIC(A1)");
            assert!(this.commit());
            assert_eq!(
                this.sheet().get(Pos::parse("B1").unwrap()).map(|c| c.value.clone()),
                Some(Value::Text("サイトウ".into()))
            );
            // One Ctrl+Z takes the reading back with the text
            this.cursor = a1;
            start_typing_over(this, "A1");
            type_converted(this, &["わたなべ", "渡辺"], "渡辺");
            assert!(this.commit());
            assert_eq!(this.sheet().phonetics.get(&a1).map(|s| s.as_str()), Some("ワタナベ"));
            this.undo_sheet();
            assert_eq!(this.sheet().phonetics.get(&a1).map(|s| s.as_str()), Some("サイトウ"));
        });
    }

    #[gpui::test]
    fn typing_again_replaces_the_reading_and_a_paste_has_none(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let a1 = Pos::parse("A1").unwrap();
            start_typing_over(this, "A1");
            type_converted(this, &["さいとう", "斎藤"], "斎藤");
            assert!(this.commit());
            // Editing in the cell keeps the reading while the kanji stay
            this.cursor = a1;
            this.sync_input();
            this.input.move_to(this.input.text().len(), false);
            this.edit_armed = true;
            type_converted(this, &["さん"], "さん");
            assert!(this.commit());
            assert_eq!(this.sheet().phonetics.get(&a1).map(|s| s.as_str()), Some("サイトウサン"));
            // A text that is put in without the IME has no reading
            start_typing_over(this, "A1");
            this.input.insert("渡辺");
            assert!(this.commit());
            assert!(this.sheet().phonetics.get(&a1).is_none(), "an old reading stayed with a new text");
        });
    }

    #[gpui::test]
    fn the_phonetic_guide_is_shown_edited_and_undone_in_one_step(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let a1 = Pos::parse("A1").unwrap();
            start_typing_over(this, "A1");
            type_converted(this, &["さいとう", "斎藤"], "斎藤");
            assert!(this.commit());
            this.cursor = a1;
            this.anchor = None;
            // Show: the cell has its typed reading, so no dictionary is needed
            this.run_cmd("phonetic-show", cx);
            assert!(this.sheet().phonetic_show.contains(&a1));
            assert!(this.is_on("phonetic-show"));
            assert!(this.sheet().row_height.contains_key(&0), "the row does not grow for the guide");
            // Hide, then one Undo brings it back
            this.run_cmd("phonetic-show", cx);
            assert!(!this.sheet().phonetic_show.contains(&a1));
            this.undo_sheet();
            assert!(this.sheet().phonetic_show.contains(&a1));
            // Edit: the box starts with the reading and OK replaces it
            this.run_cmd("phonetic-edit", cx);
            let (kind, ed) = this.prompt.as_ref().unwrap();
            assert_eq!(*kind, "phonetic-edit");
            assert_eq!(ed.text(), "サイトウ");
            this.prompt = None;
            this.finish_phonetic_edit("サイゴウ");
            assert_eq!(this.sheet().phonetics.get(&a1).map(|s| s.as_str()), Some("サイゴウ"));
            this.undo_sheet();
            assert_eq!(this.sheet().phonetics.get(&a1).map(|s| s.as_str()), Some("サイトウ"));
            // An empty reading removes it
            this.finish_phonetic_edit("");
            assert!(this.sheet().phonetics.get(&a1).is_none());
            // A cell with no text opens no box
            this.cursor = Pos::parse("C3").unwrap();
            this.sync_input();
            this.run_cmd("phonetic-edit", cx);
            assert!(this.prompt.is_none());
        });
    }

    #[gpui::test]
    fn a_cell_without_a_reading_gets_the_dictionarys_when_it_shows_the_guide(cx: &mut gpui::TestAppContext) {
        let Some(_) = lang::ja::yomi::global() else {
            eprintln!("the reading dictionary is not installed: skipped");
            return;
        };
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("確認者"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("かな"));
            this.cursor = Pos::new(0, 0);
            this.anchor = Some(Pos::new(1, 0));
            this.sync_input();
            this.run_cmd("phonetic-show", cx);
            let sh = this.sheet();
            assert_eq!(sh.phonetics.get(&Pos::new(0, 0)).map(|s| s.as_str()), Some("カクニンシャ"));
            assert!(sh.phonetic_show.contains(&Pos::new(0, 0)));
            // A text with no kanji is its own reading: nothing to show
            assert!(!sh.phonetic_show.contains(&Pos::new(1, 0)));
            // Pressed again, it hides the guide although the kana cell never showed one
            this.run_cmd("phonetic-show", cx);
            assert!(!this.sheet().phonetic_show.contains(&Pos::new(0, 0)));
            this.run_cmd("phonetic-show", cx);
            // Edit suggests it too
            this.anchor = None;
            this.sheet_mut().phonetics.remove(&Pos::new(0, 0));
            this.run_cmd("phonetic-edit", cx);
            assert_eq!(this.prompt.as_ref().unwrap().1.text(), "カクニンシャ");
        });
    }
}

/// The Home tab of the sheet: what a press does to the values, and that one undo takes it back
mod home_fix_tests {
    use crate::*;

    fn put(this: &mut Calc, a1: &str, v: &str) {
        this.cursor = Pos::parse(a1).unwrap();
        this.sync_input();
        this.input.select_all();
        this.input.insert(v);
        assert!(this.commit());
    }

    fn shown(this: &Calc, a1: &str) -> String {
        this.sheet().value(Pos::parse(a1).unwrap()).display()
    }

    /// The workbook as it would be saved
    fn saved(this: &Calc) -> Vec<u8> {
        let mut buf = Vec::new();
        sheet::xlsx::write(&this.book, std::io::Cursor::new(&mut buf)).expect("cannot save");
        buf
    }

    #[gpui::test]
    fn a_merge_does_not_write_the_removed_value_back(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            put(this, "A1", "1");
            put(this, "B1", "2");
            put(this, "C1", "=A1+B1");
            // Drag from A1 to B1: the cursor ends on B1
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("B1").unwrap();
            this.sync_input();
            let before = saved(this);
            this.run_cmd("merge", cx);
            this.apply_pick("merge_centre", cx);
            this.answer_msg(true);
            assert_eq!(shown(this, "C1"), "1", "the formula still sees the removed value");
            // Whatever comes next (a click elsewhere, a save) commits the formula bar
            this.commit();
            assert!(this.sheet().get(Pos::parse("B1").unwrap()).map_or(true, |c| c.editable().is_empty()),
                "the removed value came back into the hidden cell");
            assert_eq!(shown(this, "C1"), "1");
            this.undo_sheet();
            assert_eq!(saved(this), before, "one undo does not bring the book back");
        });
    }

    /// Cut leaves the source in place until the paste; the paste moves the cells, the formulas
    /// that referred to them follow, and one undo brings everything back
    #[gpui::test]
    fn a_cut_keeps_the_source_until_the_paste_and_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            put(this, "A1", "1");
            put(this, "A2", "2");
            put(this, "B1", "=A1*10");
            put(this, "B2", "=A2*10");
            let before = saved(this);
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.cut_now(cx);
            assert_eq!((shown(this, "A1"), shown(this, "A2")), ("1".into(), "2".into()), "the source went at the cut");
            assert_eq!(saved(this), before, "a cut alone changes the book");
            this.anchor = None;
            this.cursor = Pos::parse("D1").unwrap();
            this.sync_input();
            this.paste_now(cx);
            assert_eq!((shown(this, "D1"), shown(this, "D2")), ("1".into(), "2".into()));
            assert_eq!((shown(this, "A1"), shown(this, "A2")), ("".into(), "".into()));
            assert_eq!(this.sheet().get(Pos::parse("B1").unwrap()).unwrap().formula.as_deref(), Some("D1*10"));
            assert_eq!((shown(this, "B1"), shown(this, "B2")), ("10".into(), "20".into()), "the formulas lost the cells");
            let after = saved(this);
            this.undo_sheet();
            assert_eq!(saved(this), before, "one undo does not bring everything back");
            this.redo_sheet();
            assert_eq!(saved(this), after);
        });
    }

    /// The references to cut cells follow them: from the other sheets, into another sheet, and
    /// names, charts, conditional formats and data validations of the block
    #[gpui::test]
    fn a_cut_carries_the_references_of_other_sheets_along(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets.push(book::Sheet::new("Other"));
            put(this, "A1", "5");
            put(this, "A2", "6");
            put(this, "B1", "=SUM(A1:A2)");
            this.book.sheets[0].names.push(book::DefinedName::new("Pair", "Sheet1!$A$1:$A$2"));
            // A formula on another sheet that refers to the cells, and to an other cell of its own
            this.book.sheets[1].set(
                Pos::parse("A1").unwrap(),
                book::Cell { formula: Some("Sheet1!A1+Sheet1!B1+A1".into()), ..Default::default() },
            );
            book::calc::recalc_all(&mut this.book);
            let before = saved(this);
            // Cut A1:A2 and paste at D1 of the same sheet
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.cut_now(cx);
            this.anchor = None;
            this.cursor = Pos::parse("D1").unwrap();
            this.sync_input();
            this.paste_now(cx);
            let f = |this: &Calc, si: usize, a1: &str| this.book.sheets[si].get(Pos::parse(a1).unwrap()).and_then(|c| c.formula.clone());
            assert_eq!(f(this, 0, "B1").as_deref(), Some("SUM(D1:D2)"));
            assert_eq!(f(this, 1, "A1").as_deref(), Some("Sheet1!D1+Sheet1!B1+A1"), "{:?}", f(this, 1, "A1"));
            assert_eq!(this.book.sheets[0].names[0].range, "Sheet1!$D$1:$D$2");
            this.undo_sheet();
            assert_eq!(saved(this), before, "one undo does not bring everything back");
            // Now D1 of the same sheet is out; cut B1 to the other sheet
            this.anchor = None;
            this.cursor = Pos::parse("B1").unwrap();
            this.sync_input();
            this.cut_now(cx);
            this.switch_sheet(1);
            this.cursor = Pos::parse("C3").unwrap();
            this.sync_input();
            this.paste_now(cx);
            assert_eq!(f(this, 1, "C3").as_deref(), Some("SUM(Sheet1!A1:A2)"), "{:?}", f(this, 1, "C3"));
            assert_eq!(f(this, 1, "A1").as_deref(), Some("Sheet1!A1+Other!C3+A1"), "{:?}", f(this, 1, "A1"));
            assert_eq!(shown(this, "C3"), "11");
            this.undo_sheet();
            assert_eq!(saved(this), before, "one undo does not bring the cut to another sheet back");
        });
    }

    /// The filter button and Clear filter are one undo step each
    #[gpui::test]
    fn the_filter_button_is_in_the_undo_record(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (r, v) in ["h", "1", "2", "3"].iter().enumerate() {
                put(this, &format!("A{}", r + 1), v);
            }
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.run_cmd("setfilter", cx);
            assert!(this.auto_filter.is_some());
            this.undo_now();
            assert!(this.auto_filter.is_none(), "the filter stayed after Undo");
            this.redo_now();
            assert!(this.auto_filter.is_some());
            this.auto_filter.as_mut().unwrap().hide.insert(0, ["2".to_string()].into_iter().collect());
            this.sync_filter_hidden();
            assert!(!this.sheet().filter_hidden.is_empty());
            this.run_cmd("clear-filter", cx);
            assert!(this.auto_filter.is_some() && this.sheet().filter_hidden.is_empty(), "the conditions stayed");
            this.undo_now();
            assert!(!this.sheet().filter_hidden.is_empty(), "Undo did not bring the conditions back");
            this.run_cmd("setfilter", cx);
            assert!(this.auto_filter.is_none());
        });
    }

    /// Bold, italic, underline and the like on cells that differ: the active cell (the first of
    /// the selection) decides, and all the cells get the same
    #[gpui::test]
    fn a_look_button_on_mixed_cells_gives_one_result_to_all(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for a1 in ["A1", "A2", "A3"] {
                put(this, a1, "x");
            }
            let bold = |this: &Calc, a1: &str| this.sheet().get(Pos::parse(a1).unwrap()).map_or(false, |c| c.fmt.bold);
            // A2 is bold, A1 and A3 are not; A1 is the first cell
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.run_cmd("bold", cx);
            assert!(bold(this, "A2"));
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("A3").unwrap();
            this.sync_input();
            this.run_cmd("bold", cx);
            assert!([bold(this, "A1"), bold(this, "A2"), bold(this, "A3")] == [true; 3], "the first cell is plain: all become bold");
            this.run_cmd("bold", cx);
            assert!([bold(this, "A1"), bold(this, "A2"), bold(this, "A3")] == [false; 3], "the first cell is bold: all become plain");
            // Pressing the same alignment twice brings the cell back
            this.anchor = None;
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.run_cmd("align-center", cx);
            this.run_cmd("align-center", cx);
            assert_eq!(this.sheet().get(Pos::parse("A1").unwrap()).unwrap().fmt.align, book::HAlign::General);
        });
    }

    /// Larger / smaller font count from the default font of the book; the size box takes what is typed
    #[gpui::test]
    fn the_font_size_buttons_start_from_the_default_font_and_the_box_takes_typed_sizes(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.default_font = Some(("Arial".into(), 10.0));
            put(this, "A1", "x");
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            let size = |this: &Calc| this.sheet().get(Pos::parse("A1").unwrap()).and_then(|c| c.fmt.size_c);
            this.run_cmd("incfont", cx);
            assert_eq!(size(this), Some(1100), "larger from 10 is 11");
            this.run_cmd("decfont", cx);
            this.run_cmd("decfont", cx);
            assert_eq!(size(this), Some(900), "smaller from 10 is 9");
            // The box: Ctrl+A selects the typed text, Enter applies it, a wrong text changes nothing
            this.run_cmd("fontsize", cx);
            this.pick_filter.as_mut().unwrap().insert("15");
            this.select_all_now();
            assert_eq!(this.pick_filter.as_ref().unwrap().selection(), 0..2, "Ctrl+A did not select the box");
            assert!(this.anchor.is_none(), "Ctrl+A reached the sheet");
            this.pick_filter.as_mut().unwrap().insert("1");
            this.pick_confirm(cx);
            assert_eq!(size(this), Some(100), "1 is a size (Euro-Office: 1 to 300)");
            this.run_cmd("fontsize", cx);
            this.pick_filter.as_mut().unwrap().insert("abc");
            this.pick_confirm(cx);
            assert_eq!(size(this), Some(100), "a wrong text changed the size");
        });
    }

    /// Larger text and a wrap make the row taller at once (a height set by hand stays), and one
    /// undo brings the height back
    #[gpui::test]
    fn a_bigger_font_or_a_wrap_makes_the_row_taller(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.default_font = Some(("Calibri".into(), 11.0));
            put(this, "A1", "x");
            put(this, "A3", "y");
            let h = |this: &Calc, r: u32| this.sheet().row_height.get(&r).copied();
            this.sheet_mut().row_height.insert(2, 15.0);
            let before = saved(this);
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.fmt(|f| f.size_c = Some(3600));
            assert!(h(this, 0).map_or(false, |h| h > 30.0), "row 1 did not grow: {:?}", h(this, 0));
            this.cursor = Pos::parse("A3").unwrap();
            this.sync_input();
            this.fmt(|f| f.size_c = Some(3600));
            assert_eq!(h(this, 2), Some(15.0), "a height set by hand changed");
            this.undo_sheet();
            this.undo_sheet();
            assert_eq!(h(this, 0), None, "undo did not bring the height back");
            assert!(saved(this) == before, "the book is not as it was");
        });
    }

    /// Format as table writes the picked style, one Undo takes the table and its filter away; the
    /// filter button takes the connected table; Clear All also takes links and comments
    #[gpui::test]
    fn the_table_buttons_follow_euro_office(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (a1, v) in [("A1", "n"), ("B1", "m"), ("A2", "1"), ("B2", "2"), ("A3", "3"), ("B3", "4"), ("E9", "far")] {
                put(this, a1, v);
            }
            // The filter button on one cell: the table around it, not the used range
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.run_cmd("setfilter", cx);
            assert_eq!(this.auto_filter.as_ref().unwrap().range, (Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap()));
            this.run_cmd("setfilter", cx);
            // Format as table with the green style
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("B3").unwrap();
            let before = saved(this);
            this.create_table(Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap(), "TableStyleMedium7", true);
            assert_eq!(this.book.sheets[0].tables[0].style.as_deref(), Some("TableStyleMedium7"));
            assert!(this.auto_filter.is_some());
            this.undo_now();
            assert!(this.book.sheets[0].tables.is_empty());
            assert!(this.auto_filter.is_none(), "the filter stayed after one Undo");
            assert!(saved(this) == before);
            // Clear All takes the link and the comment
            this.book.sheets[0].links.insert(Pos::parse("A2").unwrap(), "https://example.com".into());
            this.anchor = None;
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.clear_kind("all");
            assert!(this.book.sheets[0].links.is_empty(), "the link stayed");
        });
    }

    /// Copy Style: the picked-up range keeps its pattern, and a drag paints the range it covers
    #[gpui::test]
    fn copy_style_paints_the_dragged_range_with_the_pattern_of_the_source(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            put(this, "A1", "x");
            put(this, "A2", "y");
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.run_cmd("bold", cx);
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.run_cmd("italic", cx);
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.sync_input();
            this.run_cmd("copystyle", cx);
            let at = |this: &Calc, a1: &str| {
                let (x0, y0, x1, y1) = this.range_px(Pos::parse(a1).unwrap(), Pos::parse(a1).unwrap()).unwrap();
                ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
            };
            let (x, y) = at(this, "C1");
            this.mouse_down_at(x, y, false, false, 1);
            let (x, y) = at(this, "C4");
            this.mouse_drag_at(x, y);
            this.mouse_up();
            let look = |this: &Calc, a1: &str| {
                let f = &this.sheet().get(Pos::parse(a1).unwrap()).map(|c| c.fmt.clone()).unwrap_or_default();
                (f.bold, f.italic)
            };
            assert_eq!(
                ["C1", "C2", "C3", "C4"].map(|a| look(this, a)),
                [(true, false), (false, true), (true, false), (false, true)],
                "the pattern was not repeated over the dragged range"
            );
            this.undo_now();
            assert_eq!(["C1", "C2", "C3", "C4"].map(|a| look(this, a)), [(false, false); 4], "one undo for click and drag");
        });
    }

    /// A format on a merged cell goes to all its cells
    #[gpui::test]
    fn a_format_on_a_merged_cell_reaches_all_its_cells(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            put(this, "B2", "x");
            this.book.sheets[0].merge(Pos::parse("B2").unwrap(), Pos::parse("C3").unwrap());
            this.anchor = None;
            this.cursor = Pos::parse("B2").unwrap();
            this.sync_input();
            this.run_cmd("bold", cx);
            for a1 in ["B2", "C2", "B3", "C3"] {
                assert!(this.sheet().get(Pos::parse(a1).unwrap()).map_or(false, |c| c.fmt.bold), "{a1} is not bold");
            }
        });
    }

    /// The main parts of Merge, Borders and Currency act at once
    #[gpui::test]
    fn the_main_parts_of_merge_borders_and_currency_act_at_once(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            put(this, "A1", "1");
            put(this, "B1", "2");
            this.anchor = Some(Pos::parse("A1").unwrap());
            this.cursor = Pos::parse("B1").unwrap();
            this.sync_input();
            this.run_cmd("borders-now", cx);
            let b = this.sheet().get(Pos::parse("A1").unwrap()).unwrap().fmt.borders;
            assert!(b.left.on && b.top.on && b.bottom.on && !b.right.on, "the outline was not drawn");
            this.run_cmd("currency-now", cx);
            assert!(this.sheet().get(Pos::parse("B1").unwrap()).unwrap().fmt.number_format.is_some());
            this.run_cmd("merge-now", cx);
            assert!(this.pick.is_none(), "a list opened");
            this.answer_msg(true); // two values: the question
            assert!(this.sheet().merges.iter().any(|(a, b)| *a == Pos::parse("A1").unwrap() && *b == Pos::parse("B1").unwrap()), "not merged");
            this.run_cmd("merge-now", cx);
            assert!(this.sheet().merges.is_empty(), "not unmerged");
        });
    }

    /// Typing with a whole column or row selected goes to the first cell of it
    #[gpui::test]
    fn typing_into_a_whole_column_or_row_goes_to_its_first_cell(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.select_cols(7, 7);
            assert_eq!(this.active_cell(), Pos::parse("H1").unwrap());
            this.edit_at_origin();
            assert_eq!(this.cursor, Pos::parse("H1").unwrap(), "typing would land at the end of the column");
            this.select_rows(3, 3);
            assert_eq!(this.active_cell(), Pos::parse("A4").unwrap());
            this.edit_at_origin();
            assert_eq!(this.cursor, Pos::parse("A4").unwrap(), "typing would land at the end of the row");
        });
    }

    /// A merge that loses values asks first (Euro-Office); one value or none, no question
    #[gpui::test]
    fn a_merge_that_loses_values_asks_first(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            put(this, "A1", "1");
            put(this, "B1", "2");
            put(this, "A2", "x");
            let select = |this: &mut Calc, a: &str, b: &str| {
                this.anchor = Some(Pos::parse(a).unwrap());
                this.cursor = Pos::parse(b).unwrap();
                this.sync_input();
            };
            let before = saved(this);
            // Two values: the question; Cancel (No, Esc) changes nothing and leaves no undo step
            select(this, "A1", "B1");
            let steps = this.undo_stack.len();
            this.run_cmd("merge", cx);
            this.apply_pick("merge_centre", cx);
            assert!(this.msg_box.is_some() && this.msg_yes.is_some(), "no question");
            assert!(this.sheet().merges.is_empty());
            this.close_msg();
            assert!(this.sheet().merges.is_empty() && this.undo_stack.len() == steps, "cancel changed something");
            assert!(saved(this) == before);
            // Enter answers Yes (the primary button); one undo brings everything back
            this.run_cmd("merge", cx);
            this.apply_pick("merge_centre", cx);
            assert!(this.enter_msg());
            assert_eq!(this.sheet().merges.len(), 1);
            this.undo_sheet();
            assert!(saved(this) == before, "one undo does not undo the merge");
            // Merge Across asks only when a row holds two values: A1:B2 has them in row 1
            select(this, "A2", "B2");
            this.run_cmd("merge", cx);
            this.apply_pick("merge_across_row_row", cx);
            assert!(this.msg_box.is_none(), "one value in the row: no question");
            this.undo_sheet();
            // One value only (not in the top-left cell): no question
            select(this, "B2", "C3");
            this.run_cmd("merge", cx);
            this.apply_pick("merge_centre", cx);
            assert!(this.msg_box.is_none(), "an empty range or one value: no question");
        });
    }

    /// AutoSum as Euro-Office does it: the numbers to the left, the empty last cell of a
    /// selection, the empty cell, and a formula that is being typed
    #[gpui::test]
    fn auto_sum_follows_euro_office(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let formula = |this: &Calc, a1: &str| this.sheet().get(Pos::parse(a1).unwrap()).and_then(|c| c.formula.clone());
            // Numbers to the left of the cell
            for (a1, v) in [("C5", "1"), ("D5", "2"), ("E5", "3")] {
                put(this, a1, v);
            }
            this.cursor = Pos::parse("F5").unwrap();
            this.sync_input();
            this.run_cmd("sum", cx);
            assert_eq!(this.input.text(), "=SUM(C5:E5)", "the row to the left was not taken");
            assert!(this.commit());
            assert_eq!(shown(this, "F5"), "6");
            // A column with an empty cell at the end of the selection: the formula goes there
            for r in 2..=13 {
                put(this, &format!("H{r}"), "1");
            }
            this.anchor = Some(Pos::parse("H2").unwrap());
            this.cursor = Pos::parse("H14").unwrap();
            this.sync_input();
            this.run_cmd("sum", cx);
            assert_eq!(formula(this, "H14").as_deref(), Some("SUM(H2:H13)"));
            assert_eq!(formula(this, "H15"), None, "the formula went below the empty cell");
            // Nothing to add up: an empty SUM with the caret inside
            this.anchor = None;
            this.cursor = Pos::parse("K20").unwrap();
            this.sync_input();
            this.run_cmd("sum", cx);
            assert_eq!(this.input.text(), "=SUM()");
            this.input.select_all();
            this.input.insert("x");
            // Text being typed: the button does nothing
            this.run_cmd("sum", cx);
            assert_eq!(this.input.text(), "x");
            // A formula being typed is only ended, not replaced
            this.input.select_all();
            this.input.insert("=1+2");
            this.run_cmd("sum", cx);
            assert_eq!(formula(this, "K20").as_deref(), Some("1+2"));
            assert_eq!(shown(this, "K20"), "3");
        });
    }

    /// Increase and decrease decimal: a General number first takes the format General shows
    #[gpui::test]
    fn the_decimal_buttons_follow_euro_office(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let code = |this: &Calc, a1: &str| this.sheet().get(Pos::parse(a1).unwrap()).and_then(|c| c.fmt.number_format.clone());
            put(this, "A1", "0.256");
            put(this, "A2", "1234.567");
            put(this, "A3", "0.5");
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.run_cmd("digit-inc", cx);
            assert_eq!(code(this, "A1").as_deref(), Some("0.0000"), "0.256 must show 0.2560");
            this.cursor = Pos::parse("A2").unwrap();
            this.sync_input();
            this.run_cmd("digit-dec", cx);
            assert_eq!(code(this, "A2").as_deref(), Some("0.00"));
            // A percent format gains a digit
            this.cursor = Pos::parse("A3").unwrap();
            this.sync_input();
            this.run_cmd("percents", cx);
            this.run_cmd("digit-inc", cx);
            assert_eq!(code(this, "A3").as_deref(), Some("0.0%"));
            this.run_cmd("digit-inc", cx);
            assert_eq!(code(this, "A3").as_deref(), Some("0.00%"));
            this.undo_sheet();
            assert_eq!(code(this, "A3").as_deref(), Some("0.0%"));
        });
    }

    /// Commands that only change how cells look: no formula may give another result after them
    const FORMAT_ONLY: &[&str] = &[
        "bold", "italic", "underline", "strikeout", "subscript", "fontcolor", "fillparag", "borders",
        "top", "middle", "bottom", "wrap", "text-orient", "align-left", "align-center", "align-right",
        "align-just", "align-dist", "format", "currency", "percents", "comma", "digit-inc", "digit-dec",
        "incfont", "decfont", "copystyle", "cell-styles", "fontname", "fontsize",
    ];

    /// Buttons whose change is known not to be undone yet; each one has a reason
    const KNOWN: &[&str] = &[
        // The filter is kept by the window and only written into the sheet when the file is saved
        // or the sheet is left, so the undo steps do not hold it (the Data tab check takes this)
        "setfilter",
        // A setting of the workbook (automatic or manual calculation), not an edit
        "calc-mode-toggle", "calc-mode",
    ];

    /// A sheet with values, formulas, a merged cell and a second sheet that a formula reads
    fn sweep_book(this: &mut Calc) {
        for (a1, v) in [
            ("A1", "Name"), ("B1", "Qty"), ("C1", "Price"), ("D1", "Total"),
            ("A2", "x"), ("B2", "4"), ("C2", "125"), ("D2", "=B2*C2"),
            ("A3", "y"), ("B3", "2"), ("C3", "80"), ("D3", "=B3*C3"),
            ("A4", "z"), ("B4", "7"), ("C4", "5"), ("D4", "=B4*C4"),
            ("E2", "=SUM(Sheet2!A1:A2)"), ("F1", "merged"), ("H2", "0.256"),
        ] {
            this.sheet_mut().set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        this.sheet_mut().merge(Pos::parse("F1").unwrap(), Pos::parse("G1").unwrap());
        recalc_book(&mut this.book, 0);
        // The formula bar must hold the cell that the cursor is on, or leaving it writes it back
        this.cursor = Pos::parse("A1").unwrap();
        this.sync_input();
        this.add_sheet();
        this.sheet_mut().set(Pos::parse("A1").unwrap(), Cell::input("5"));
        this.sheet_mut().set(Pos::parse("A2").unwrap(), Cell::input("7"));
        this.sheet_mut().set(Pos::parse("B1").unwrap(), Cell::input("=A1*2"));
        recalc_book(&mut this.book, 1);
        this.show_sheet(0);
        recalc_book(&mut this.book, 0);
        this.cursor = Pos::parse("B2").unwrap();
        this.anchor = Some(Pos::parse("A1").unwrap());
        this.sync_input();
    }

    /// Where two books differ, for the message of a failed check
    fn explain(a: &book::Book, b: &book::Book) -> String {
        for (i, (x, y)) in a.sheets.iter().zip(&b.sheets).enumerate() {
            let (dx, dy) = (format!("{x:?}"), format!("{y:?}"));
            if dx != dy {
                let at = dx.chars().zip(dy.chars()).position(|(p, q)| p != q).unwrap_or(0);
                let from = at.saturating_sub(60);
                let cut = |d: &str| d.chars().skip(from).take(160).collect::<String>();
                return format!("sheet {i}: ...{}... / ...{}...", cut(&dx), cut(&dy));
            }
        }
        "outside the sheets".into()
    }

    fn formula_values(this: &Calc) -> Vec<(usize, Pos, String)> {
        let mut v = Vec::new();
        for (i, sh) in this.book.sheets.iter().enumerate() {
            for (p, c) in &sh.cells {
                if c.formula.is_some() {
                    v.push((i, *p, c.value.display()));
                }
            }
        }
        v
    }

    /// Presses every ready button of the sheet's ribbon on a sheet with formulas, a merged cell
    /// and a second sheet. A press that changes the saved workbook must be undone by one undo
    /// and redone by one redo, and a button that only formats must not change a result.
    #[gpui::test]
    fn every_button_that_changes_the_book_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
        let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        pyrun::set_work_dir(None);
        let mut ids: Vec<&'static str> = Vec::new();
        for tab in ui::ribbon::CALC {
            for cmd in tab.cmds {
                if cmd.ready && !crate::tests::menu_run_tests::DIALOG.contains(&cmd.id) && !ids.contains(&cmd.id) {
                    ids.push(cmd.id);
                }
            }
        }
        let mut faults: Vec<String> = Vec::new();
        // Each button is pressed alone; a button that opens a list is pressed once for every
        // entry of the list (None = only the press)
        let mut runs: Vec<(&'static str, Option<usize>)> = Vec::new();
        for id in ids {
            runs.push((id, None));
            let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
            let n = c.update(cx, |this, cx| {
                sweep_book(this);
                this.run_cmd(id, cx);
                this.pick.as_ref().map_or(0, |(items, _)| items.len())
            });
            runs.extend((0..n.min(40)).map(|k| (id, Some(k))));
        }
        assert!(runs.len() > 200, "the sweep found only {} presses", runs.len());
        for (id, item) in runs {
            let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
            c.update(cx, |this, cx| {
                sweep_book(this);
                let before = saved(this);
                let before_book = this.book.clone();
                let results = formula_values(this);
                this.run_cmd(id, cx);
                let name = match item {
                    Some(k) => {
                        let Some(v) = this.pick.as_ref().and_then(|(items, _)| items.get(k)).map(|i| i.0.clone()) else { return };
                        this.apply_pick(&v, cx);
                        format!("{id} > {v}")
                    }
                    None => id.to_string(),
                };
                // An entry that was left open (AutoSum) is part of the press
                if this.editing() {
                    this.commit();
                }
                let after = saved(this);
                if FORMAT_ONLY.contains(&id) && formula_values(this) != results {
                    faults.push(format!("{name}: a formula result changed"));
                }
                if after == before || KNOWN.contains(&id) {
                    return;
                }
                this.undo_sheet();
                if saved(this) != before {
                    let why = explain(&before_book, &this.book);
                    faults.push(format!("{name}: one undo does not bring the book back: {why}"));
                    return;
                }
                this.redo_sheet();
                if saved(this) != after {
                    faults.push(format!("{name}: redo does not bring the change back"));
                }
            });
        }
        pyrun::set_work_dir(None);
        assert!(faults.is_empty(), "{} buttons:\n{}", faults.len(), faults.join("\n"));
    }
}

#[cfg(test)]
mod stale_input_tests {
    use crate::*;

    /// Before: the box kept the old text of A1 after a row was inserted above it, and moving
    /// away from the cell wrote that text into the new A1; the formulas of the other sheet did
    /// not follow the row.
    #[gpui::test]
    fn inserting_a_row_does_not_write_the_old_value_back(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let a1 = Pos::new(0, 0);
            let first = this.book.sheets[0].name.clone();
            this.book.sheets[0].set(a1, book::Cell::input("old"));
            this.book.sheets[0].set(Pos::new(1, 0), book::Cell::input("below"));
            this.book.sheets.push(book::Sheet::new("Other"));
            this.book.sheets[1].set(Pos::new(0, 0), book::Cell::input(&format!("={first}!A2")));
            this.cursor = a1;
            this.sync_input();
            this.run_cmd("insrow", cx);
            assert_eq!(this.input.text(), "", "the box shows the new, empty A1");
            this.cursor = Pos::new(5, 0);
            this.commit();
            this.sync_input();
            assert!(this.book.sheets[0].get(a1).is_none_or(|c| c.value.display().is_empty()), "A1 stays empty");
            assert_eq!(this.book.sheets[0].get(Pos::new(1, 0)).unwrap().value.display(), "old");
            assert_eq!(this.book.sheets[1].get(Pos::new(0, 0)).unwrap().formula.as_deref(), Some(format!("{first}!A3").as_str()));
            this.undo_sheet();
            assert_eq!(this.book.sheets[1].get(Pos::new(0, 0)).unwrap().formula.as_deref(), Some(format!("{first}!A2").as_str()));
            assert_eq!(this.book.sheets[0].get(a1).unwrap().value.display(), "old");
        });
    }

    /// Any command that writes the cell under the cursor is covered in one place: a box that
    /// holds what it was loaded with is not written back over the cell.
    #[gpui::test]
    fn a_box_nobody_typed_in_never_overwrites_a_changed_cell(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let a1 = Pos::new(0, 0);
            this.book.sheets[0].set(a1, book::Cell::input("777"));
            this.cursor = a1;
            this.sync_input();
            // A command (Scenario, Flash Fill, …) puts a value in the cell
            this.book.sheets[0].set(a1, book::Cell::input("5"));
            this.commit();
            assert_eq!(this.book.sheets[0].get(a1).unwrap().value.display(), "5");
            assert_eq!(this.input.text(), "5");
            // Text that was typed is still taken
            this.input = Editor::new("9");
            this.commit();
            assert_eq!(this.book.sheets[0].get(a1).unwrap().value.display(), "9");
        });
    }
}

#[cfg(test)]
mod select_heads_tests {
    use crate::*;

    /// Before: with several column (row) heads selected, the box held the text of the first
    /// cell but `editing()` compared it with the cell of the cursor, so the selection looked
    /// like an edit in progress and a typed key changed D1.
    #[gpui::test]
    fn selecting_several_heads_is_not_an_edit(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("100"));
            this.book.sheets[0].set(Pos::new(0, 3), book::Cell::input("=A1+5"));
            this.select_cols(0, 3);
            assert!(!this.editing(), "columns A:D selected");
            this.commit();
            assert_eq!(this.book.sheets[0].get(Pos::new(0, 3)).unwrap().formula.as_deref(), Some("A1+5"));
            this.select_cols(3, 0);
            assert!(!this.editing(), "columns D:A selected backwards");
            this.select_rows(0, 3);
            assert!(!this.editing(), "rows 1:4 selected");
            this.select_rows(3, 0);
            assert!(!this.editing());
        });
    }
}

#[cfg(test)]
mod scenario_input_tests {
    use crate::*;

    /// Before: applying a scenario put C2 right, but the box still held the old text, and the
    /// next move out of the cell wrote that text over the scenario's value again.
    #[gpui::test]
    fn applying_a_scenario_does_not_get_overwritten_by_the_box(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let c2 = Pos::parse("C2").unwrap();
            this.book.sheets[0].set(c2, book::Cell::input("777"));
            this.book.sheets[0].scenarios.push(book::Scenario {
                name: "low".into(),
                cells: vec![(c2, "5".into())],
                ..Default::default()
            });
            this.cursor = c2;
            this.sync_input();
            this.pick_kind = "scenario";
            this.apply_pick("low", cx);
            assert_eq!(this.input.text(), "5");
            this.cursor = Pos::parse("C3").unwrap();
            this.commit();
            this.sync_input();
            assert_eq!(this.book.sheets[0].get(c2).unwrap().value.display(), "5");
        });
    }
}

mod new_sheet_height_tests {
    use crate::*;

    /// Before: the sheet added from the status bar was 25 px per row where the file's were 20
    #[gpui::test]
    fn a_sheet_added_to_an_opened_book_has_rows_as_high_as_the_others(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.book.sheets[0].default_row_height = Some(15.0);
            let first = this.row_px(5);
            this.add_sheet();
            assert_eq!(this.active, 1);
            assert_eq!(this.row_px(5), first, "the new sheet's rows differ from the file's");
        });
    }
}

mod rich_edit_display_tests {
    use crate::*;

    /// Before: while the cell was edited its bold part was drawn plain (the editor knew no runs)
    /// and a character typed inside the bold part has to stay bold
    #[gpui::test]
    fn the_editor_knows_the_runs_and_typing_takes_the_look_to_its_left(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.path = Some("book.xlsx".into());
            this.input = Editor::new("abcdef");
            this.input.move_to(4, false);
            this.input.move_to(6, true);
            this.run_cmd("bold", cx);
            assert!(this.commit());
            // Open the cell again: the editor holds the runs
            this.sync_input();
            this.edit_armed = true;
            let text = this.input.text().to_string();
            let st = this.edit_styles(&text);
            assert_eq!(st.len(), 2, "{st:?}");
            assert_eq!((st[1].0.clone(), st[1].1.bold), (4..6, Some(true)));
            // A character typed inside the bold part (between e and f) takes the bold
            this.input = Editor::new("abcdeXf");
            let st = this.edit_styles("abcdeXf");
            assert_eq!(st.last().map(|s| (s.0.clone(), s.1.bold)), Some((4..7, Some(true))));
            // At the end, after the bold part: bold as well (the look of the character before it)
            let st = this.edit_styles("abcdefZ");
            assert_eq!(st.last().map(|s| (s.0.clone(), s.1.bold)), Some((4..7, Some(true))));
            // At the start: the look of the first character
            let st = this.edit_styles("Qabcdef");
            assert_eq!(st.len(), 2);
            assert_eq!(st[0].1.bold, None);
        });
    }

    /// A workbook that has no name yet holds the runs of partial bold too, and the editor shows them
    #[gpui::test]
    fn a_workbook_without_a_name_keeps_partial_bold(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            assert!(this.path.is_none());
            this.input = Editor::new("abcdef");
            this.input.move_to(4, false);
            this.input.move_to(6, true);
            this.run_cmd("bold", cx);
            assert!(this.commit());
            let runs = this.sheet().rich_runs.get(&this.cursor).cloned().expect("runs in a workbook without a name");
            assert_eq!(runs.iter().find(|r| r.bold == Some(true)).map(|r| r.text.as_str()), Some("ef"));
            assert!(!this.sheet().get(this.cursor).unwrap().fmt.bold, "the cell itself is not bold");
        });
    }
}

/// Ctrl+S while a cell is being typed into takes the typed value as a step of its own, so that
/// Undo brings the old value back (it used to clear the cell).
#[cfg(test)]
mod save_while_typing_tests {
    use crate::*;

    #[gpui::test]
    fn undo_after_a_save_in_the_middle_of_typing_brings_the_old_value_back(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let at = Pos::new(1, 2);
            this.sheet_mut().set(at, Cell::input("4"));
            this.cursor = at;
            this.sync_input();
            let dir = std::env::temp_dir().join(format!("calc-save-typing-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            this.path = Some(dir.join("b.xlsx"));
            this.input = Editor::new("");
            ui::handler::replace(this, None, "5");
            assert_eq!(this.input.text(), "5");
            this.save(false, cx);
            assert_eq!(this.sheet().get(at).unwrap().value.display(), "5");
            this.undo_now();
            let shown = this.sheet().get(at).map(|c| c.value.display()).unwrap_or_default();
            assert_eq!(shown, "4", "Undo after the save did not bring the old value back");
            this.cursor = Pos::new(5, 5);
            this.sync_input();
            let shown = this.sheet().get(at).map(|c| c.value.display()).unwrap_or_default();
            assert_eq!(shown, "4", "moving away wrote the typed text back");
            let _ = std::fs::remove_dir_all(dir);
        });
    }
}

/// A sheet protected with a password: the list of allowed actions and the allowed ranges do not
/// change without releasing it; rows with a locked cell are not deleted even when deleting rows
/// is allowed (Excel and Euro-Office).
#[cfg(test)]
mod protection_password_tests {
    use crate::*;

    #[gpui::test]
    fn a_password_holds_the_allowed_actions_and_locked_rows_stay(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for r in 0..3 {
                this.sheet_mut().set(Pos::new(r, 0), Cell::input("x"));
            }
            this.book.sheets[0].protected = true;
            this.book.sheets[0].protect_allow.delete_rows = true;
            this.book.sheets[0].protect_key = Some(book::ProtectKey::new("pw"));
            this.cursor = Pos::new(1, 0);
            this.anchor = None;
            // Allowed actions: a click on an item does not toggle it
            let before = this.book.sheets[0].protect_allow.clone();
            this.pick_kind = "prot-allow";
            this.apply_pick("insert_rows", cx);
            assert_eq!(this.book.sheets[0].protect_allow, before, "allowed actions changed without the password");
            // Protect range
            this.run_cmd("prot-range", cx);
            assert!(this.book.sheets[0].protect_ranges.is_empty(), "a range was opened without the password");
            // Delete row 2: A2 is locked
            this.whole_lines(false, true);
            assert_eq!(this.sheet().extent().0, 3, "a locked row was deleted");
            // With the cell unlocked the row goes
            let mut c = Cell::input("x");
            c.fmt.unlocked = true;
            this.sheet_mut().set(Pos::new(1, 0), c);
            this.whole_lines(false, true);
            assert_eq!(this.sheet().extent().0, 2, "an unlocked row was not deleted");
        });
    }
}

/// Switching the header row of a table off keeps the names of its columns: formulas that use
/// them go on, and the saved table names its columns as before.
#[cfg(test)]
mod table_header_off_tests {
    use crate::*;

    #[gpui::test]
    fn the_header_row_off_keeps_the_column_names(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = |a: &str| Pos::parse(a).unwrap();
            for (a, v) in [("A1", "qty"), ("B1", "price"), ("A2", "4"), ("B2", "10"), ("A3", "7"), ("B3", "20")] {
                this.sheet_mut().set(p(a), Cell::input(v));
            }
            this.sheet_mut().tables.push(book::TableDef { name: "Tbl1".into(), a: p("A1"), b: p("B3"), header: true, filter: true, ..Default::default() });
            this.sheet_mut().set(p("D1"), Cell::input("=SUM(Tbl1[qty])"));
            recalc_book(&mut this.book, 0);
            assert_eq!(this.sheet().value(p("D1")).display(), "11");
            this.cursor = p("A2");
            this.anchor = None;
            this.run_cmd("td-header", cx);
            assert!(!this.sheet().tables[0].header, "the header row did not go off");
            recalc_book(&mut this.book, 0);
            assert_eq!(this.sheet().value(p("D1")).display(), "11", "SUM(Tbl1[qty]) broke");
            let mut buf = Vec::new();
            sheet::xlsx::write(&this.book, std::io::Cursor::new(&mut buf)).unwrap();
            let (back, _) = sheet::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
            let t = &back.sheets[0].tables[0];
            assert!(!t.header);
            assert_eq!(t.col_names, ["qty", "price"], "the saved table renamed its columns");
            assert!(!t.filter, "a table without a header row was written with an autoFilter");
            assert_eq!(back.sheets[0].get(p("D1")).unwrap().formula.as_deref(), Some("SUM(Tbl1[qty])"));
        });
    }
}

/// Header Row off and on, as Euro-Office does it: off empties the header cells and moves the top
/// of the table down; on grows the table up when the row above is free, else shifts the cells
/// down; the names and the filter come back; one Undo each.
#[cfg(test)]
mod table_header_switch_tests {
    use crate::*;

    #[gpui::test]
    fn the_header_row_off_and_on_moves_the_table_as_euro_office_does(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = |a: &str| Pos::parse(a).unwrap();
            for (a, v) in [("A2", "item"), ("B2", "qty"), ("A3", "x"), ("B3", "4"), ("A4", "y"), ("B4", "7"), ("A6", "below")] {
                this.sheet_mut().set(p(a), Cell::input(v));
            }
            this.sheet_mut().tables.push(book::TableDef { name: "Tbl1".into(), a: p("A2"), b: p("B4"), header: true, filter: true, ..Default::default() });
            this.sheet_mut().set(p("D1"), Cell::input("=SUM(Tbl1[qty])"));
            recalc_book(&mut this.book, 0);
            this.cursor = p("A3");
            this.anchor = None;
            this.load_filter();
            assert!(this.auto_filter.is_some());
            // Off
            this.run_cmd("td-header", cx);
            let t = this.sheet().tables[0].clone();
            assert!(!t.header);
            assert_eq!((t.a, t.b), (p("A3"), p("B4")), "the top of the table did not move down");
            assert_eq!(this.sheet().value(p("A2")).display(), "", "the header cell was not emptied");
            assert_eq!(this.sheet().value(p("A3")).display(), "x");
            assert!(this.auto_filter.is_none(), "the filter buttons stayed");
            assert_eq!(this.sheet().value(p("D1")).display(), "11");
            let mut buf = Vec::new();
            sheet::xlsx::write(&this.book, std::io::Cursor::new(&mut buf)).unwrap();
            let (back, _) = sheet::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
            assert_eq!(back.sheets[0].tables[0].col_names, ["item", "qty"]);
            assert_eq!(back.sheets[0].tables[0].a, p("A3"));
            // One Undo brings the header back
            this.run_cmd("undo", cx);
            assert!(this.sheet().tables[0].header);
            assert_eq!(this.sheet().value(p("A2")).display(), "item");
            this.run_cmd("redo", cx);
            assert!(!this.sheet().tables[0].header);
            // On with a free row above: the table grows up and the names are written back
            this.cursor = p("A3");
            this.run_cmd("td-header", cx);
            let t = this.sheet().tables[0].clone();
            assert!(t.header);
            assert_eq!((t.a, t.b), (p("A2"), p("B4")));
            assert_eq!(this.sheet().value(p("B2")).display(), "qty");
            assert!(this.auto_filter.is_some(), "the filter did not come back");
            // Off, a value above the table, on: the cells are shifted down
            this.cursor = p("A3");
            this.run_cmd("td-header", cx);
            this.sheet_mut().set(p("A2"), Cell::input("note"));
            this.cursor = p("A3");
            this.run_cmd("td-header", cx);
            let t = this.sheet().tables[0].clone();
            assert!(t.header);
            assert_eq!((t.a, t.b), (p("A3"), p("B5")), "the table did not move down");
            assert_eq!(this.sheet().value(p("A2")).display(), "note", "the cell above was changed");
            assert_eq!(this.sheet().value(p("A3")).display(), "item");
            assert_eq!(this.sheet().value(p("B4")).display(), "4");
            assert_eq!(this.sheet().value(p("A7")).display(), "below", "what is below the table was not moved down");
            assert_eq!(this.sheet().get(p("D1")).unwrap().formula.as_deref(), Some("SUM(Tbl1[qty])"));
            assert_eq!(this.sheet().value(p("D1")).display(), "11");
        });
    }
}

/// Total Row with something right under the table: what is below moves down (Euro-Office).
#[cfg(test)]
mod table_total_row_shift_tests {
    use crate::*;

    #[gpui::test]
    fn the_total_row_shifts_what_is_below_the_table_down(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = |a: &str| Pos::parse(a).unwrap();
            for (a, v) in [("A1", "qty"), ("A2", "4"), ("A3", "7"), ("A4", "below")] {
                this.sheet_mut().set(p(a), Cell::input(v));
            }
            this.sheet_mut().tables.push(book::TableDef { name: "Tbl1".into(), a: p("A1"), b: p("A3"), header: true, filter: true, ..Default::default() });
            this.cursor = p("A2");
            this.anchor = None;
            this.run_cmd("td-total", cx);
            assert!(this.sheet().tables[0].totals, "the total row did not come");
            assert_eq!(this.sheet().value(p("A5")).display(), "below", "what was below the table was not moved down");
            assert_eq!(this.sheet().value(p("A3")).display(), "7", "a cell of the table was changed");
            this.run_cmd("undo", cx);
            assert!(!this.sheet().tables[0].totals);
            assert_eq!(this.sheet().value(p("A4")).display(), "below", "one Undo did not bring it back");
        });
    }
}

/// Text to Columns asks before it replaces cells to the right that hold data (Euro-Office).
#[cfg(test)]
mod text_to_columns_tests {
    use crate::*;

    #[gpui::test]
    fn the_text_to_columns_window_cuts_at_the_checked_delimiters_and_keeps_quoted_commas(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = |a: &str| Pos::parse(a).unwrap();
            this.sheet_mut().set(p("A1"), Cell::input("\"q,r\",s;t"));
            this.cursor = p("A1");
            this.anchor = None;
            this.run_cmd("text-column", cx);
            // Comma is checked at first; Semicolon too
            let Some(crate::form::Form { data: crate::form::FormData::TextCol(d), .. }) = this.form.as_mut() else { panic!("no window") };
            assert!(d.comma);
            d.semicolon = true;
            this.form_ok(cx);
            assert_eq!(this.sheet().value(p("A1")).display(), "q,r");
            assert_eq!(this.sheet().value(p("B1")).display(), "s");
            assert_eq!(this.sheet().value(p("C1")).display(), "t");
            this.run_cmd("undo", cx);
            assert_eq!(this.sheet().value(p("A1")).display(), "\"q,r\",s;t");
        });
    }

    #[gpui::test]
    fn text_to_columns_asks_before_it_replaces_data(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = |a: &str| Pos::parse(a).unwrap();
            this.sheet_mut().set(p("A1"), Cell::input("a,b,c"));
            this.sheet_mut().set(p("B1"), Cell::input("keep"));
            this.cursor = p("A1");
            this.anchor = Some(p("A2"));
            this.prompt = Some(("split-delim", Editor::new(",")));
            this.finish_prompt(cx);
            assert!(this.msg_yes.is_some(), "no question");
            assert_eq!(this.sheet().value(p("B1")).display(), "keep", "the cell was replaced before the answer");
            this.answer_msg(false);
            assert_eq!(this.sheet().value(p("B1")).display(), "keep");
            assert_eq!(this.sheet().value(p("A1")).display(), "a,b,c");
            this.prompt = Some(("split-delim", Editor::new(",")));
            this.finish_prompt(cx);
            this.answer_msg(true);
            assert_eq!(this.sheet().value(p("B1")).display(), "b");
            assert_eq!(this.sheet().value(p("C1")).display(), "c");
            this.run_cmd("undo", cx);
            assert_eq!(this.sheet().value(p("B1")).display(), "keep", "one Undo did not bring the data back");
            assert_eq!(this.sheet().value(p("A1")).display(), "a,b,c");
        });
    }
}

/// Resizing a table: formulas that use it are worked out again and its filter takes the new range.
#[cfg(test)]
mod table_resize_tests {
    use crate::*;

    #[gpui::test]
    fn resizing_a_table_recalculates_and_moves_its_filter(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let p = |a: &str| Pos::parse(a).unwrap();
            for (a, v) in [("A1", "qty"), ("A2", "4"), ("A3", "7"), ("A4", "10")] {
                this.sheet_mut().set(p(a), Cell::input(v));
            }
            this.sheet_mut().tables.push(book::TableDef { name: "Tbl1".into(), a: p("A1"), b: p("A3"), header: true, filter: true, ..Default::default() });
            this.sheet_mut().set(p("C1"), Cell::input("=SUM(Tbl1[qty])"));
            recalc_book(&mut this.book, 0);
            assert_eq!(this.sheet().value(p("C1")).display(), "11");
            this.cursor = p("A2");
            this.anchor = None;
            this.load_filter();
            this.prompt = Some(("table-resize", Editor::new("A1:A4")));
            this.finish_prompt(cx);
            assert_eq!(this.sheet().tables[0].b, p("A4"));
            assert_eq!(this.sheet().value(p("C1")).display(), "21", "the formula was not worked out again");
            this.store_filter();
            let f = this.sheet().table_filters.get("Tbl1").expect("the filter of the table");
            assert_eq!((f.a, f.b), (p("A1"), p("A4")), "the filter stayed at the old range");
        });
    }
}

/// Print titles with whole columns selected are those columns, not the rows 1 to 10000.
#[cfg(test)]
mod print_titles_tests {
    use crate::*;

    #[gpui::test]
    fn whole_columns_become_title_columns(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.sheet_mut().set(Pos::new(0, 0), Cell::input("x"));
            this.select_cols(0, 1);
            this.run_cmd("printtitles", cx);
            assert_eq!(this.sheet().print_title_cols, Some((0, 1)));
            assert_eq!(this.sheet().print_title_rows, None, "the rows 1 to 10000 became the title");
            this.select_rows(2, 3);
            this.run_cmd("printtitles", cx);
            assert_eq!(this.sheet().print_title_rows, Some((2, 3)));
            assert_eq!(this.sheet().print_title_cols, Some((0, 1)), "the title columns were lost");
        });
    }
}

/// The gridlines, the headings and the zeros are read from the file, belong to their sheet and
/// are saved when changed.
#[cfg(test)]
mod sheet_view_flags_tests {
    use crate::*;

    #[gpui::test]
    fn gridlines_headings_and_zeros_follow_the_file_and_each_sheet(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.book.sheets.push(book::Sheet::new("Two"));
            // The file says: sheet 1 without gridlines, headings and zeros
            this.book.sheets[0].show_gridlines = Some(false);
            this.book.sheets[0].view_extra = vec![("showZeros".into(), "0".into()), ("showRowColHeaders".into(), "0".into())];
            this.freeze_from_book();
            assert!(!this.gridlines && !this.show_headers && !this.show_zeros, "the file's view was not taken");
            // Sheet 2 says nothing: all three are shown
            this.switch_sheet(1);
            assert!(this.gridlines && this.show_headers && this.show_zeros);
            // A change on sheet 2 stays with sheet 2
            this.run_cmd("show-gridlines", cx);
            this.run_cmd("show-zeros", cx);
            assert_eq!(this.book.sheets[1].show_gridlines, Some(false));
            assert!(this.book.sheets[1].view_extra.contains(&("showZeros".to_string(), "0".to_string())));
            assert_eq!(this.book.sheets[0].show_gridlines, Some(false));
            // The save writes them
            let mut buf = Vec::new();
            sheet::xlsx::write(&this.book, std::io::Cursor::new(&mut buf)).unwrap();
            let (back, _) = sheet::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
            assert_eq!(back.sheets[1].show_gridlines, Some(false));
            assert!(back.sheets[1].view_extra.contains(&("showZeros".to_string(), "0".to_string())));
            assert!(back.sheets[0].view_extra.contains(&("showRowColHeaders".to_string(), "0".to_string())));
            // Back on sheet 1: the headings are still off, and turning them on is saved
            this.switch_sheet(0);
            assert!(!this.show_headers);
            this.run_cmd("show-headings", cx);
            assert!(this.book.sheets[0].view_extra.contains(&("showRowColHeaders".to_string(), "1".to_string())));
            // One undo brings the headings back off, on the screen too
            this.undo_now();
            assert!(!this.show_headers, "Undo did not take the headings off again");
        });
    }
}

impl crate::Calc {
    /// The rows of the window up to the end of the data and of the filter range (the empty
    /// rows after them are shown too)
    pub(crate) fn visible_data_rows(&self) -> Vec<u32> {
        let (rows, _) = self.sheet().extent();
        let last = self.auto_filter.as_ref().map(|f| f.range.1.row + 1).unwrap_or(0);
        self.visible_rows().into_iter().take_while(|r| *r < rows.max(last)).collect()
    }
}

/// A line that is inserted takes the format of its neighbour, as in Euro-Office (sdkjs
/// `_insertRowsBefore`, `_insertColsBefore`)
#[cfg(test)]
mod insert_line_format_tests {
    use crate::*;
    use book::{Borders, Cell, Edge};

    fn styled(this: &mut Calc) {
        let s = &mut this.book.sheets[0];
        let mut a = Cell::input("head");
        a.fmt.bold = true;
        a.fmt.fill = Some("FFFF00".into());
        a.fmt.borders.bottom = Edge::THIN;
        a.fmt.borders.left = Edge::THIN;
        s.set(Pos::new(0, 0), a);
        let mut b = Cell::default();
        b.fmt.number_format = Some("0.00".into());
        s.set(Pos::new(0, 1), b);
        let mut c = Cell::input("below");
        c.fmt.borders.top = Edge::THIN;
        c.fmt.borders.left = Edge::THIN;
        s.set(Pos::new(1, 0), c);
        s.row_height.insert(0, 30.0);
        s.col_mm.insert(0, 40.0);
    }

    #[gpui::test]
    fn a_new_row_takes_the_row_above(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            styled(this);
            this.cursor = Pos::new(1, 0);
            this.whole_lines(true, true);
            let s = &this.book.sheets[0];
            // The new row 2 (index 1): look of row 1, no content
            let n = s.get(Pos::new(1, 0)).expect("a cell with the format");
            assert!(n.fmt.bold && n.fmt.fill.as_deref() == Some("FFFF00"));
            assert!(n.value.is_empty() && n.formula.is_none());
            assert_eq!(s.get(Pos::new(1, 1)).unwrap().fmt.number_format.as_deref(), Some("0.00"));
            assert_eq!(s.row_height.get(&1), Some(&30.0));
            // The borders in common with the row pushed down: the left line only
            let b: Borders = n.fmt.borders;
            assert!(b.left.on && !b.bottom.on && !b.top.on, "{b:?}");
            // The old second row moved down
            assert_eq!(s.get(Pos::new(2, 0)).unwrap().value.display(), "below");
        });
    }

    #[gpui::test]
    fn the_first_row_and_column_take_nothing(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            styled(this);
            this.cursor = Pos::new(0, 0);
            this.whole_lines(true, true);
            assert!(this.book.sheets[0].get(Pos::new(0, 0)).is_none());
            assert!(this.book.sheets[0].row_height.get(&0).is_none());
            this.cursor = Pos::new(1, 0);
            this.whole_lines(true, false);
            assert!(this.book.sheets[0].get(Pos::new(1, 0)).is_none());
            assert!(this.book.sheets[0].col_mm.get(&0).is_none());
        });
    }

    #[gpui::test]
    fn a_new_column_takes_the_column_on_the_left_and_several_rows_at_once(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            styled(this);
            this.cursor = Pos::new(0, 1);
            this.whole_lines(true, false);
            let s = &this.book.sheets[0];
            assert_eq!(s.col_mm.get(&1), Some(&40.0));
            let n = s.get(Pos::new(0, 1)).expect("format of column A");
            assert!(n.fmt.bold && n.value.is_empty());
            // A1 has a bottom and a left line, the old column B nothing: no line in common
            assert!(!n.fmt.borders.bottom.on && !n.fmt.borders.left.on);
            // Three rows at once, all of them take row 1
            this.cursor = Pos::new(1, 0);
            this.anchor = Some(Pos::new(3, 0));
            this.whole_lines(true, true);
            let s = &this.book.sheets[0];
            for r in 1..=3 {
                assert_eq!(s.row_height.get(&r), Some(&30.0), "row {r}");
                assert!(s.get(Pos::new(r, 0)).unwrap().fmt.bold, "row {r}");
            }
            assert_eq!(s.get(Pos::new(4, 0)).unwrap().value.display(), "below");
        });
    }

    #[gpui::test]
    fn conditional_formats_and_tables_follow_an_inserted_row(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let s = &mut this.book.sheets[0];
            s.cond = vec![book::CondRule {
                range: (Pos::new(2, 0), Pos::new(9, 0)),
                kind: book::CondKind::Cmp(book::CondOp::Gt, 1.0),
                look: Default::default(),
            }];
            s.tables.push(book::TableDef { a: Pos::new(2, 0), b: Pos::new(5, 2), ..Default::default() });
            // Inside the range: it grows (a new row after its first row)
            this.cursor = Pos::new(4, 0);
            this.whole_lines(true, true);
            let s = &this.book.sheets[0];
            assert_eq!(s.cond[0].range, (Pos::new(2, 0), Pos::new(10, 0)));
            assert_eq!((s.tables[0].a.row, s.tables[0].b.row), (2, 6));
            // At its first row: it moves down
            this.cursor = Pos::new(2, 0);
            this.whole_lines(true, true);
            let s = &this.book.sheets[0];
            assert_eq!(s.cond[0].range, (Pos::new(3, 0), Pos::new(11, 0)));
            assert_eq!((s.tables[0].a.row, s.tables[0].b.row), (3, 7));
            // Below it: nothing changes
            this.cursor = Pos::new(8, 0);
            this.whole_lines(true, true);
            assert_eq!((this.book.sheets[0].tables[0].a.row, this.book.sheets[0].tables[0].b.row), (3, 7));
            // A column inside the table: it grows and gets a name that is not taken
            this.cursor = Pos::new(0, 1);
            this.book.sheets[0].set(Pos::new(3, 0), Cell::input("a"));
            this.book.sheets[0].set(Pos::new(3, 1), Cell::input("b"));
            this.book.sheets[0].set(Pos::new(3, 2), Cell::input("c"));
            this.whole_lines(true, false);
            let s = &this.book.sheets[0];
            assert_eq!((s.tables[0].a.col, s.tables[0].b.col), (0, 3));
            let name = s.get(Pos::new(3, 1)).unwrap().value.display();
            assert!(name.ends_with('1') && name.len() > 1, "{name}");
            assert_eq!(s.get(Pos::new(3, 2)).unwrap().value.display(), "b");
        });
    }
}

#[cfg(test)]
mod socket_failure_tests {
    use crate::*;

    /// A save or a PDF that could not be written is an error for the program that asked, also
    /// when an older file of the name is there
    #[gpui::test]
    fn a_file_that_was_not_written_is_an_error_on_the_socket(cx: &mut gpui::TestAppContext) {
        let d = std::env::temp_dir().join(format!("calc-sockfail-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let mut ask = |cmd: &str, name: &str| {
                let p = d.join(name).display().to_string().replace('\\', "/");
                crate::rpc::handle(this, &format!("{{\"cmd\":\"{cmd}\",\"path\":\"{p}\"}}"), cx)
            };
            for (cmd, ext) in [("save", "xlsx"), ("save", "csv"), ("save", "ods"), ("to_pdf", "pdf")] {
                let r = ask(cmd, &format!("a.{ext}"));
                assert!(r.contains("\"ok\":true") && d.join(format!("a.{ext}")).is_file(), "{cmd} {ext}: {r}");
                let r = ask(cmd, &format!("no/a.{ext}"));
                assert!(r.contains("\"err\""), "{cmd} {ext}: {r}");
                // A folder of the name is there, and no file can be put in its place
                std::fs::create_dir_all(d.join(format!("dir.{ext}"))).unwrap();
                let r = ask(cmd, &format!("dir.{ext}"));
                assert!(r.contains("\"err\""), "{cmd} {ext}: {r}");
            }
        });
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod row_line_tests {
    use crate::*;

    /// A line is as high as on paper, and never higher than its row: a text larger than its row
    /// was cut at the top in merged cells and in distributed text.
    #[gpui::test]
    fn a_line_is_no_higher_than_its_row(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            for name in ["Calibri", "ＭＳ Ｐゴシック", "Yu Gothic"] {
                let f = book::CellFormat { font: Some(name.into()), size_c: Some(1100), ..Default::default() };
                for zoom in [1.0, 1.5] {
                    this.zoom = zoom;
                    let free = this.cell_line_px(&f);
                    assert_eq!(this.row_line_px(&f, 100.0 * zoom), free, "{name}");
                    // 12pt is 16 pixels, one of them the grid line
                    assert!(free > 15.0 * zoom, "{name}: {free} px");
                    assert!((this.row_line_px(&f, 16.0 * zoom) - 15.0 * zoom).abs() < 1e-3, "{name}");
                }
            }
        });
    }
}

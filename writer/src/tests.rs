//! writer の試験(main.rs から純移動 2026-08-08。分割の1歩目 —
//! calc と同じ作法: 純移動だけ、挙動と文言は一切変えない)。
//! 中の `use crate::*` は移動先でも同じ意味になるよう `use crate::*` に直した
//!
//! # 言語を決めてから回してください
//!
//! calc の試験と同じで、ここも**画面の日本語の文言を直に見ます**。
//! `OFFICE_LANG=ja cargo test -p writer` で回してください。
//! 理由は `calc/src/tests.rs` の頭に書いてあります(2026-08-30)。

#[cfg(test)]
mod cell_edit_tests {
    use crate::*;

    fn doc_with_table() -> Document {
        let cell = |s: &str| typeset::Cellbox {
            paragraphs: vec![typeset::Paragraph {
                runs: vec![typeset::Run {
                    text: s.into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut d = Document::plain("本文");
        d.blocks.push(typeset::Block::Table(typeset::Table {
            col_mm: vec![],
            rows: vec![vec![cell("品名"), cell("金額")]],
            ..Default::default()
        }));
        d
    }

    #[test]
    fn cell_text_can_be_read_and_written() {
        let d = doc_with_table();
        let t = d.tables().next().unwrap();
        assert_eq!(cell_text(&t.rows[0][0]), "品名");
        let mut c = t.rows[0][0].clone();
        set_cell_text(&mut c, "型式\n数量", None);
        assert_eq!(c.paragraphs.len(), 2, "段落に割れていない");
        assert_eq!(cell_text(&c), "型式\n数量");
    }

    #[test]
    fn cell_formatting_survives_the_write_back() {
        let d = doc_with_table();
        let mut c = d.tables().next().unwrap().rows[0][0].clone();
        c.paragraphs[0].align = typeset::Align::Center;
        c.paragraphs[0].runs[0].fmt.bold = true;
        set_cell_text(&mut c, "直した", None);
        assert_eq!(c.paragraphs[0].align, typeset::Align::Center, "揃えが消えた");
        assert!(c.paragraphs[0].runs[0].fmt.bold, "太字が消えた");
    }

    #[test]
    fn a_cell_with_bold_and_plain_words_keeps_its_runs_when_a_letter_is_typed() {
        let d = doc_with_table();
        let mut c = d.tables().next().unwrap().rows[0][0].clone();
        let mut run = c.paragraphs[0].runs[0].clone();
        run.text = "太字".into();
        run.fmt.bold = true;
        let mut plain = run.clone();
        plain.text = "と普通".into();
        plain.fmt.bold = false;
        c.paragraphs[0].runs = vec![run, plain];
        set_cell_text(&mut c, "太字と普通の", None);
        let runs: Vec<(&str, bool)> = c.paragraphs[0].runs.iter().map(|r| (r.text.as_str(), r.fmt.bold)).collect();
        assert_eq!(runs, vec![("太字", true), ("と普通の", false)]);
    }
}

#[cfg(test)]
mod find_tests {
    use crate::*;

    fn w(text: &str) -> (Editor, Editor, Editor) {
        (Editor::new(text), Editor::new(""), Editor::new(""))
    }

    // find_next/replace の中身はエディタ操作の列なので、
    // ここでは検索の規則(後ろから・一周する)だけを関数で確かめる
    fn next_hit(text: &str, term: &str, from: usize) -> Option<usize> {
        text[from..].find(term).map(|i| from + i).or_else(|| text.find(term))
    }

    #[test]
    fn search_starts_after_the_caret() {
        let t = "誤りを直す。誤りは残さない。";
        let first = next_hit(t, "誤り", 0).unwrap();
        let second = next_hit(t, "誤り", first + "誤り".len()).unwrap();
        assert!(second > first);
    }

    #[test]
    fn search_wraps_to_the_top_when_it_reaches_the_end() {
        let t = "誤りを直す。";
        // 「直」の後ろ(文字境界)から探す。実物の from はカーソル位置なので常に境界
        let from = "誤りを直".len();
        let hit = next_hit(t, "誤り", from);
        assert_eq!(hit, Some(0), "一周していない");
    }

    #[test]
    fn says_so_when_there_is_nothing() {
        assert_eq!(next_hit("本文", "存在しない", 0), None);
        let _ = w("x");
    }
}

/// **メニューのボタンを全部おして、落ちないか・繋がっているかを見る。**
/// リボンに ready で並ぶものは、ここで実際に run_cmd を通す
/// (ダイアログを開くものだけは、開いた窓が閉じられないので外す)。
/// GUI は起こさない — gpui の試験用の場で Writer を作って叩く
#[cfg(test)]
pub(crate) mod menu_run_tests {
    use crate::*;

    /// ファイル選択の窓を開くボタン。**試験では押さない** —
    /// rfd は実際に窓を出しに行くので、画面の無い試験では返ってこない
    /// (踏んで確かめた。実機での確認に回す)
    pub(super) const DIALOG: &[&str] = &[
        "open", "save", "pdf", "plug-macros", "insimage", "text-from-file",
        "inschart",
        "insequation",
        // Not a window, but pressed twice it writes a macro into the folder of the
        // document (here the folder of the samples)
        "macros-record",
    ];

    /// **4つの一覧が開いて畳める**(2026-08-22 に旗4つを鍵1つにした)。
    ///
    /// 前は bool が4つあり、開くたびに残り3つを倒す行が要りました。
    /// 1つにしたので「倒し忘れ」が書けません。それを見ます。
    /// **表示 > ターミナル** で端末のパネルが出て、もう一度で閉じる。閉じても
    /// シェルは残る(2026-09-08)
    #[cfg(unix)]
    #[gpui::test]
    fn the_terminal_pane_toggles_and_keeps_its_shell(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            assert!(!this.terminal_open && this.terminal.is_none());
            this.run_cmd("terminal", cx);
            assert!(this.terminal_open, "開かない: {}", this.status);
            assert!(this.terminal.is_some(), "シェルが起きない: {}", this.status);
            this.run_cmd("terminal", cx);
            assert!(!this.terminal_open && this.terminal.is_some(), "閉じてもシェルは残す");
        });
    }

    /// **docx の画面も、文書自身の既定(段落後の空き・行間)を当てて組む**
    /// (2026-09-08)。前は互換の文書を素通しで組んでいたので、`w:docDefaults`
    /// の 10pt の空きと 1.15 の行間が画面だけ消え、行が重なって見えた
    /// (PDF と PNG は合成していたので正しかった)
    #[gpui::test]
    fn a_docx_screen_keeps_the_documents_default_spacing(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = typeset::adoc::parse("一つ目の段落。\n\n二つ目の段落。\n").unwrap();
            let second_y = |this: &mut Writer, d: &typeset::Document| {
                this.set_doc(d.clone());
                this.native = false;
                this.lay();
                let ys: Vec<f32> = this.page.lines.iter().filter(|l| l.from_body).map(|l| l.y_mm).collect();
                assert!(ys.len() >= 2, "行が2本出ない: {ys:?}");
                ys[1] - ys[0]
            };
            let plain = second_y(this, &d);
            d.space_after_pt = Some(10.0);
            let spaced = second_y(this, &d);
            // 10pt = 3.5mm ほど広がる
            assert!(spaced > plain + 3.0, "段落後の空きが画面で消えている: {plain} → {spaced}");
        });
    }

    /// The line breaking level of the Advanced settings page: a new document is at the high
    /// level and the row changes it; for AsciiDoc the row is dimmed and does nothing
    #[gpui::test]
    fn the_kinsoku_level_row_changes_a_docx_and_is_dimmed_for_adoc(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let cell = |this: &Writer| {
                let rows = this.option_rows();
                rows.iter().find(|r| r.label == ui::t!("kinsoku_level")).expect("the row is missing").cells[0].clone()
            };
            // An untitled document starts as AsciiDoc: high level, dimmed
            assert!(this.doc.kinsoku_rules.strict);
            assert!(matches!(cell(this), ui::filemenu::OptCell::Disabled(_)));
            this.native = false;
            assert!(matches!(cell(this), ui::filemenu::OptCell::Button { text, .. } if text == ui::t!("kinsoku_high")));
            this.option_click("set-kinsoku", cx);
            assert!(!this.doc.kinsoku_rules.strict && this.dirty);
            assert!(matches!(cell(this), ui::filemenu::OptCell::Button { text, .. } if text == ui::t!("kinsoku_standard")));
            this.native = true;
            assert!(matches!(cell(this), ui::filemenu::OptCell::Disabled(_)));
            this.option_click("set-kinsoku", cx);
            assert!(!this.doc.kinsoku_rules.strict, "a dimmed row does nothing");
        });
    }

    /// The row "Load pictures from" of the Advanced settings page cycles folder, computer,
    /// network and web. The tests do not write the settings file
    #[gpui::test]
    fn the_image_from_row_cycles_the_four_places(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let text = |this: &Writer| -> String {
                let rows = this.option_rows();
                let row = rows.iter().find(|r| r.label == ui::t!("image_from")).expect("the row is missing");
                match &row.cells[0] {
                    ui::filemenu::OptCell::Button { id, text } => {
                        assert_eq!(id, "set-image-from");
                        text.clone()
                    }
                    _ => panic!("not a button"),
                }
            };
            let (folder, computer, network, web) = (
                ui::t!("image_from_folder"),
                ui::t!("image_from_computer"),
                ui::t!("image_from_network"),
                ui::t!("image_from_web"),
            );
            assert_eq!(text(this), computer);
            this.option_click("set-image-from", cx);
            assert_eq!(text(this), network);
            assert_eq!(this.image_from, typeset::adoc::ImageFrom::Network);
            assert_eq!(this.status.to_string(), ui::t!("image_from_next_open"));
            this.option_click("set-image-from", cx);
            assert_eq!(text(this), web);
            assert_eq!(this.image_from, typeset::adoc::ImageFrom::Web);
            this.option_click("set-image-from", cx);
            assert_eq!(text(this), folder);
            this.option_click("set-image-from", cx);
            assert_eq!(text(this), computer);
        });
    }

    /// **項目での Enter と Backspace は Word と同じ**(2026-09-11 発注者)。
    /// 空の項目で Enter → 印が外れて普通の段落(段落は増えない)。
    /// 項目の頭で Backspace → 1 回目は印、2 回目は字下げ、3 回目で前とつながる
    #[gpui::test]
    fn enter_and_backspace_on_a_list_item_follow_word(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = Document::plain("甲\n乙\n");
            for b in d.blocks.iter_mut() {
                if let typeset::Block::Para(p) = b { p.list = typeset::ListKind::Bullet; }
            }
            this.set_doc(d);
            // 3 つ目(空)の項目で Enter: 印だけ外れ、段落は 3 つのまま
            let n = this.ed.text().len();
            this.ed.move_to(n, false);
            assert!(this.enter_on_empty_list_item(), "空の項目の Enter は印を外す");
            let lists: Vec<_> = this.doc.paragraphs().map(|p| p.list).collect();
            assert_eq!(lists, vec![typeset::ListKind::Bullet, typeset::ListKind::Bullet, typeset::ListKind::None]);
            assert_eq!(this.doc.paragraphs().count(), 3, "段落は増えない");
            // 字のある項目では Enter は普通の改行に任せる
            this.ed.move_to(0, false);
            assert!(!this.enter_on_empty_list_item());
            // 「乙」の頭で Backspace: 1 回目は印が外れて字下げが残る
            this.ed.move_to(4, false);
            assert!(this.backspace_at_para_head());
            let p = this.doc.paragraphs().nth(1).unwrap();
            assert_eq!(p.list, typeset::ListKind::None);
            assert_eq!(p.indent, 1, "本文の位置を保つ字下げ");
            // 2 回目: 字下げが外れる
            assert!(this.backspace_at_para_head());
            assert_eq!(this.doc.paragraphs().nth(1).unwrap().indent, 0);
            // 3 回目: もう何も外す物が無い → 普通の Backspace に任せる
            assert!(!this.backspace_at_para_head());
            // 段落の途中(「甲」の後ろ)では触らない
            this.ed.move_to(3, false);
            assert!(!this.backspace_at_para_head());
        });
    }

    /// Deleting a paragraph that is empty, or the whole of one, leaves the next one its own
    /// properties; BackSpace at the start of a docx paragraph takes the alignment, then the
    /// indent, before it joins (Euro-Office)
    #[gpui::test]
    fn a_paragraph_keeps_its_own_properties_when_the_one_before_goes(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut doc = Document::plain("one\n\nthree");
            if let Some(typeset::Block::Para(p)) = doc.blocks.last_mut() {
                p.align = typeset::Align::Right;
            }
            this.set_doc(doc);
            this.native = false;
            let aligns = |this: &Writer| this.doc.paragraphs().map(|p| p.align).collect::<Vec<_>>();
            use typeset::Align::{Center, Left, Right};
            // BackSpace at the start of "three": right, centre, left, then the empty one goes
            this.ed.move_to(5, false);
            assert!(this.backspace_at_para_head());
            assert_eq!(aligns(this), [Left, Left, Center]);
            assert!(this.backspace_at_para_head());
            assert_eq!(aligns(this), [Left, Left, Left]);
            assert!(!this.backspace_at_para_head());
            this.doc.blocks.iter_mut().for_each(|b| {
                if let typeset::Block::Para(p) = b {
                    if p.runs.iter().any(|r| r.text == "three") {
                        p.align = Right;
                    }
                }
            });
            // Delete on the empty paragraph
            this.ed.move_to(4, false);
            this.editor().delete();
            this.on_edited();
            assert_eq!(this.doc.body_text(), "one\nthree");
            assert_eq!(aligns(this), [Left, Right]);
            // the whole of the first paragraph
            this.ed.move_to(0, false);
            this.ed.move_to(4, true);
            this.editor().insert("");
            this.on_edited();
            assert_eq!(this.doc.body_text(), "three");
            assert_eq!(aligns(this), [Right]);
        });
    }

    /// **下線と取り消し線は adoc の文書でも効く**(2026-09-11 発注者。太字・斜体と
    /// 同じ「意味の書式」)。文字色などの見た目のボタンは今までどおりスタイルの
    /// 一覧へ案内する
    #[gpui::test]
    fn underline_and_strike_apply_in_a_native_document(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("下線の試し。\n二つ目。"));
            assert!(this.native, "adoc の文書のはず");
            this.ed.select_all();
            this.run_cmd("underline", cx);
            assert!(this.doc.paragraphs().flat_map(|p| p.runs.iter()).all(|r| r.fmt.underline), "下線が付かない");
            this.run_cmd("strikeout", cx);
            assert!(this.doc.paragraphs().flat_map(|p| p.runs.iter()).all(|r| r.fmt.strike), "取り消し線が付かない");
            // もう一度押すと外れる
            this.run_cmd("underline", cx);
            assert!(this.doc.paragraphs().flat_map(|p| p.runs.iter()).all(|r| !r.fmt.underline), "下線が外れない");
            // 文字色はスタイルの一覧へ (the right panel is open at the start now; close it first)
            this.rp_open = false;
            this.run_cmd("fontcolor", cx);
            assert!(this.rp_open, "文字色はスタイルの一覧を開く");
        });
    }

    #[gpui::test]
    fn at_most_one_list_is_open(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            // **意味だけの文書では書体と大きさは押せません**(look_guard。
            // スタイルの一覧へ案内する道になっています)。互換の文書にして
            // から見ます — ここで見たいのは一覧の開け閉めだけです
            this.native = false;
            for id in ["fontname", "fontsize", "parastyle", "inssymbol"] {
                this.run_cmd(id, cx);
                assert_eq!(this.open_list, Some(id), "{id} が開かない");
                // もう一度押すと畳む(トグル)
                this.run_cmd(id, cx);
                assert_eq!(this.open_list, None, "{id} がトグルで畳めない");
            }
            // **別の一覧を押したら、前のは畳まれる**
            this.run_cmd("fontname", cx);
            this.run_cmd("parastyle", cx);
            assert_eq!(this.open_list, Some("parastyle"), "乗り換えられない");
            // 一覧でないボタンを押したら畳む
            this.run_cmd("bold", cx);
            assert_eq!(this.open_list, None, "他のボタンで畳まれない");
        });
    }

    #[gpui::test]
    fn every_button_runs_without_panicking(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        for tab in ui::ribbon::WRITER {
            for cmd in tab.cmds {
                if !cmd.ready || DIALOG.contains(&cmd.id) {
                    continue;
                }
                let id = cmd.id;
                let label = cmd.label;
                w.update(cx, |this, cx| {
                    // 本文が空だと何も起きないボタンがあるので、毎回中身を入れておく
                    if this.ed.text().is_empty() {
                        this.set_doc(Document::plain("見出し\n本文の字。"));
                    }
                    this.ed.select_all();
                    this.run_cmd(id, cx);
                    let st = this.status.to_string();
                    assert!(
                        !st.contains("未配線"),
                        "「{label}」({id}) が未配線: {st}"
                    );
                });
            }
        }
    }

    /// 押すと入切するボタンは、2回押すと元に戻る(1手で戻せる方針)
    #[gpui::test]
    fn a_toggle_button_returns_on_the_second_press(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        for id in [
            "ruler", "darkmode", "hidenchars", "nav",
            "show-statusbar", "show-right", "co-showcomment", "direction",
            "multipage",
        ] {
            w.update(cx, |this, cx| {
                let before = this.toggled(id);
                this.run_cmd(id, cx);
                let mid = this.toggled(id);
                assert_ne!(before, mid, "「{id}」を押しても変わらない");
                this.run_cmd(id, cx);
                assert_eq!(before, this.toggled(id), "「{id}」が元に戻らない");
            });
        }
    }

    /// **見本の文書を開いた状態でも**全部のボタンが通る。
    /// 空の文書と違い、表・見出し・記入欄・縦書きが入っているので、
    /// 「前提があるときの道」も通る(sample/writer が検査の材料)
    #[gpui::test]
    fn every_button_runs_on_the_sample_files_too(cx: &mut gpui::TestAppContext) {
        // The macros button makes the folder of the opened sample the binder of Python, a
        // global the macros dialog tests also set and read: hold their lock and put it back
        let _g = crate::macro_tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::path::Path::new("../sample/writer");
        let dir = if dir.exists() {
            dir.to_path_buf()
        } else {
            std::path::Path::new("sample/writer").to_path_buf()
        };
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return; // 見本が無い環境では黙って飛ばす(失敗にはしない)
        };
        let mut files: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("docx"))
            .collect();
        files.sort();
        assert!(!files.is_empty(), "見本が無い: {}", dir.display());
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        for f in files {
            w.update(cx, |this, _| this.open(f.clone()));
            for tab in ui::ribbon::WRITER {
                for cmd in tab.cmds {
                    if !cmd.ready || DIALOG.contains(&cmd.id) {
                        continue;
                    }
                    let (id, label) = (cmd.id, cmd.label);
                    let name = f.file_name().unwrap().to_string_lossy().to_string();
                    w.update(cx, |this, cx| {
                        this.run_cmd(id, cx);
                        let st = this.status.to_string();
                        assert!(
                            !st.contains("未配線"),
                            "{name} で「{label}」({id}) が未配線: {st}"
                        );
                    });
                }
            }
        }
        pyrun::set_work_dir(None);
    }

    /// **押した結果が本当に文書に出るか。** status だけ見ても
    /// 「押せるのに何も起きない」は捕まらないので、モデルを見る
    #[gpui::test]
    fn the_main_buttons_really_change_the_document(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let fresh = |this: &mut Writer| {
            // **docx を開いた状態で見ます。** adoc 形式では見た目のボタンが
            // スタイルの面へ案内するので、直に掛かるかを見るのはこちら
            this.native = false;
            this.set_doc(Document::plain("あいうえお\nかきくけこ"));
            this.ed.move_to(0, false);
            this.ed.move_to(15, true); // 1段落目を選ぶ
        };
        // 文字書式
        for (id, get) in [
            ("bold", (|f: &typeset::CharFormat| f.bold) as fn(&typeset::CharFormat) -> bool),
            ("italic", |f| f.italic),
            ("underline", |f| f.underline),
            ("strikeout", |f| f.strike),
            ("superscript", |f| f.superscript),
        ] {
            w.update(cx, |this, cx| {
                fresh(this);
                this.run_cmd(id, cx);
                let f = this.doc.char_format_at(0..15);
                assert!(get(&f), "「{id}」が字に効いていない");
            });
        }
        // 段落の性質
        w.update(cx, |this, cx| {
            fresh(this);
            this.run_cmd("align-center", cx);
            assert_eq!(this.doc.paragraphs().next().unwrap().align, Align::Center);
            this.run_cmd("align-dist", cx);
            assert_eq!(this.doc.paragraphs().next().unwrap().align, Align::Distribute);
            this.run_cmd("markers", cx);
            assert_eq!(this.doc.paragraphs().next().unwrap().list, ListKind::Bullet);
            this.run_cmd("incoffset", cx);
            assert!(this.doc.paragraphs().next().unwrap().indent >= 1, "a selected item changes its level");
            this.run_cmd("paracolor", cx);
            assert!(this.doc.paragraphs().next().unwrap().shade.is_some());
            this.run_cmd("borders", cx);
            assert!(this.doc.paragraphs().next().unwrap().boxed);
            this.run_cmd("dropcap", cx);
            assert!(this.doc.paragraphs().next().unwrap().dropcap);
        });
        // 文書ぜんたい
        w.update(cx, |this, cx| {
            fresh(this);
            let n0 = this.doc.paragraphs().count();
            this.run_cmd("instable-go", cx);
            assert_eq!(this.doc.tables().count(), 1, "表が入らない");
            this.run_cmd("blankpage", cx);
            assert!(this.doc.paragraphs().count() > n0, "空白ページが入らない");
            this.run_cmd("watermark", cx);
            assert!(this.wm_edit, "透かしのパネルが開かない");
            this.run_cmd("watermark", cx);
            this.run_cmd("pagecolor", cx);
            assert_eq!(this.open_list, Some("sp-pagecolor"), "the page colour opens the palette");
            this.palette_pick("sp-pagecolor", ui::palette::Pick::Color("DDEEFF".into()));
            assert_eq!(this.doc.page_color.as_deref(), Some("DDEEFF"), "紙の色が変わらない");
            this.run_cmd("columns", cx);
            this.choose_list("columns", "2", cx);
            assert!(this.pg.cols() > 1, "段組みにならない");
            this.run_cmd("pageorient", cx);
            this.choose_list("pageorient", "landscape", cx);
            assert!(this.pg.w_mm > this.pg.h_mm, "向きが変わらない");
            this.run_cmd("hyphenation", cx);
            this.choose_list("hyphenation", "auto", cx);
            assert!(this.doc.hyphenate, "ハイフネーションが入らない");
        });
        // 見出し → 目次 → 相互参照の的(しおり)
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("章のはじめ\n本文です。"));
            this.ed.move_to(0, false);
            // 見出しにするのは「テキストの追加」(parastyle は一覧のパネルを開く)
            this.run_cmd("add-text", cx);
            assert!(
                matches!(
                    this.doc.paragraphs().next().unwrap().style,
                    typeset::ParaStyle::Heading(_)
                ),
                "見出しにならない"
            );
            this.run_cmd("parastyle", cx);
            assert_eq!(this.open_list, Some("parastyle"), "段落のスタイルの一覧が開かない");
            this.run_cmd("parastyle", cx);
            this.run_cmd("toc-update", cx);
            assert!(
                this.doc
                    .paragraphs()
                    .any(|p| matches!(p.style, typeset::ParaStyle::Toc(_))),
                "目次が入らない"
            );
            // Do not write the prefix here by hand, because the template changes
            // in translated languages. **Check that the second one becomes number 2**
            // as well. If the first one is not counted, every figure stays at number 1,
            // which is a bug you cannot notice in Japanese.
            this.run_cmd("caption", cx);
            assert!(
                this.doc.body_text().contains(&ui::tf!("figure", 1)),
                "図表番号が入らない: {}",
                this.doc.body_text()
            );
            this.run_cmd("caption", cx);
            assert!(
                this.doc.body_text().contains(&ui::tf!("figure", 2)),
                "2つ目の図表番号が 2 にならない(1つ目を数えそこねている): {}",
                this.doc.body_text()
            );
        });
        // 配色(見出しの色が付く)
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("題"));
            this.ed.move_to(0, false);
            this.run_cmd("add-text", cx);
            this.run_cmd("colorschemas", cx);
            let colored = this
                .doc
                .paragraphs()
                .flat_map(|p| &p.runs)
                .any(|r| r.fmt.color.is_some());
            assert!(colored, "配色で色が付かない");
        });
        // ペン(描いた筆が文書に残る)
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("紙"));
            this.run_cmd("pen", cx);
            assert!(this.tool.is_some(), "ペンにならない");
            this.ink_begin(10.0, 10.0);
            this.ink_move(20.0, 20.0);
            this.ink_end();
            assert!(!this.doc.ink.is_empty(), "筆が残らない");
        });
    }

    /// Furigana comes from the reading dictionary and nothing leaves the machine.
    /// A machine without the dictionary skips this test.
    #[gpui::test]
    fn furigana_works_from_the_dictionary_without_a_target(cx: &mut gpui::TestAppContext) {
        if !ui::dict::available() {
            return;
        }
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("路地を歩く。"));
            this.run_cmd("ai-furigana", cx);
            let st = this.status.to_string();
            assert!(st.contains("ふりがな"), "ふりがなの報せが出ない: {st}");
        });
    }

    /// 記入欄(フォーム)は押した種類の欄が本当に入る
    #[gpui::test]
    fn the_form_button_inserts_a_field(cx: &mut gpui::TestAppContext) {
        use typeset::SdtKind as K;
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        for (id, want) in [
            ("form-text", K::Text),
            ("form-image", K::Picture),
            ("form-email", K::Email),
            ("form-phone", K::Phone),
            ("form-complex", K::Complex),
            ("form-signature", K::Signature),
            ("controls", K::Text),
        ] {
            w.update(cx, |this, cx| {
                this.set_doc(Document::plain(""));
                this.run_cmd(id, cx);
                let kinds: Vec<_> = this
                    .doc
                    .paragraphs()
                    .flat_map(|p| &p.runs)
                    .filter_map(|r| r.fmt.sdt.as_ref().map(|s| s.kind))
                    .collect();
                assert!(kinds.contains(&want), "「{id}」で {want:?} が入らない: {kinds:?}");
            });
        }
    }

    /// 実物様式(機構の実施要領様式)が writer の読み書きに通り、
    /// python-docx と docxtpl がそのまま読めることを見る。
    /// 様式や道具が無い環境では黙って飛ばす(失敗にはしない)
    #[test]
    fn a_real_template_works_with_the_read_write_and_template_tools() {
        let src = std::path::Path::new(
            "/mnt/sdb/home/dev/ドキュメント/機構/yoryou-yoshiki",
        );
        let Ok(rd) = std::fs::read_dir(src) else { return };
        let py = if std::path::Path::new("../.venv/bin/python").exists() {
            std::path::PathBuf::from("../.venv/bin/python")
        } else {
            find_python()
        };
        let ok = std::process::Command::new(&py)
            .args(["-c", "import docx, docxtpl"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("jo-yoshiki-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut n = 0;
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|e| e.to_str()) != Some("docx") {
                continue;
            }
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            let bytes = std::fs::read(&p).unwrap();
            let (doc, _) = ooxml::read(std::io::Cursor::new(bytes.clone()))
                .unwrap_or_else(|e| panic!("{name} が読めない: {e}"));
            let out = dir.join(&name);
            let f = std::fs::File::create(&out).unwrap();
            ooxml::write_with(
                &doc,
                Some(std::io::Cursor::new(bytes)),
                std::io::BufWriter::new(f),
            )
            .unwrap_or_else(|e| panic!("{name} が書けない: {e}"));
            // 保存し直したものを python-docx と docxtpl で開く
            let check = format!(
                "import docx\nfrom docxtpl import DocxTemplate\n\
                 docx.Document({out:?})\n\
                 print(sorted(DocxTemplate({out:?}).get_undeclared_template_variables()))",
                out = out.to_string_lossy()
            );
            let py_path = dir.join("check.py");
            std::fs::write(&py_path, check).unwrap();
            let o = std::process::Command::new(&py).arg(&py_path).output().unwrap();
            assert!(
                o.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            n += 1;
        }
        eprintln!("実物様式 {n} 件が通った");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 「名前」ボタンで記入欄に名前が付く(docx の w:tag。マクロの fill の鍵)
    #[gpui::test]
    fn a_form_field_can_be_named(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain(""));
            this.run_cmd("form-text", cx); // 欄が入りカーソルは欄の直後
            this.run_cmd("form-name", cx); // 名前のパネルが開く
            assert!(this.sd_open && this.sd_naming, "名前のパネルが開かない");
            this.sd_ed = Editor::new("氏名");
            this.sd_commit();
            let tags: Vec<_> = this
                .doc
                .paragraphs()
                .flat_map(|p| &p.runs)
                .filter_map(|r| r.fmt.sdt.as_ref().map(|s| s.tag.clone()))
                .collect();
            assert!(tags.contains(&"氏名".to_string()), "名前が付かない: {tags:?}");
            // 欄の外で押すとパネルは開かず、ことばで断る
            this.set_doc(Document::plain("ただの字"));
            this.ed.move_to(0, false);
            this.run_cmd("form-name", cx);
            assert!(!this.sd_open, "欄が無いのにパネルが開く");
        });
    }
}

#[cfg(test)]
mod url_tests {
    use crate::resolve_url;

    #[test]
    fn a_relative_url_resolves_from_the_current_place() {
        let b = "http://ex.jp/a/b.html";
        assert_eq!(resolve_url(b, "c.html"), "http://ex.jp/a/c.html");
        assert_eq!(resolve_url(b, "/x/y"), "http://ex.jp/x/y");
        assert_eq!(resolve_url(b, "https://o.jp/z"), "https://o.jp/z");
        assert_eq!(resolve_url(b, "//o.jp/z"), "http://o.jp/z");
        assert_eq!(resolve_url("http://ex.jp", "p.html"), "http://ex.jp/p.html");
    }
}

#[cfg(test)]
mod wiring_tests {
    #[test]
    fn every_ready_ribbon_button_is_wired_up() {
        // 「押せるのに何も起きない」を仕組みで止める
        for tab in ui::ribbon::WRITER {
            for cmd in tab.cmds {
                if cmd.ready {
                    assert!(
                        crate::Writer::HANDLED.contains(&cmd.id),
                        "「{}」({}) は ready なのに run_cmd が知らない",
                        cmd.label, cmd.id
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod page_setup_tests {
    use crate::*;

    #[test]
    fn a_paper_change_survives_saving() {
        // 画面で変えただけで docx に書かれないなら、それは飾り
        let mut d = Document::plain("本文");
        let mut pg = typeset::PageSetup::default();
        std::mem::swap(&mut pg.w_mm, &mut pg.h_mm); // 横向き
        d.page = Some(pg);
        d.sect_raw = Some(format!(
            "<w:sectPr><w:pgSz w:w=\"{}\" w:h=\"{}\" w:orient=\"landscape\"/>\
             <w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\"/></w:sectPr>",
            (pg.w_mm * 56.6929) as i64, (pg.h_mm * 56.6929) as i64));
        let mut buf = Vec::new();
        ooxml::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = ooxml::read(std::io::Cursor::new(&buf)).unwrap();
        let bp = back.page.expect("用紙が消えた");
        assert!(bp.w_mm > bp.h_mm, "横向きが消えた: {}×{}", bp.w_mm, bp.h_mm);
    }

    /// **A section printed the other way round is stacked that way on the
    /// screen too** (`w:sectPr/w:pgSz w:orient`, ECMA-376 17.6.13).
    ///
    /// Word's business plan template 8989d4b5 turns 6 of its 21 pages
    /// sideways. The paper path stacks each page on the paper its section
    /// names, and the screen goes through the same `paginate_full` and
    /// `fold_print`, so the two cannot drift apart (2026-09-21).
    #[gpui::test]
    fn a_landscape_section_is_stacked_sideways_on_the_screen(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let is_vertical = typeset::PageSetup::default();
            let mut horizontal = is_vertical;
            std::mem::swap(&mut horizontal.w_mm, &mut horizontal.h_mm);
            // 1 つ目の節(縦)は最初の段落で終わり、残りが 2 つ目の節(横)
            let mut d = typeset::Document::plain("一枚目\n二枚目");
            if let Some(typeset::Block::Para(p)) = d.blocks.first_mut() {
                p.sect = Some(typeset::SectionBreak {
                    raw: String::new(),
                    page: is_vertical,
                    continuous: false, hf: Default::default(),
                });
            }
            d.page = Some(horizontal);
            this.doc = d;
            this.pg = horizontal;
            this.relayout();
            assert!(this.page_papers.len() >= 2, "紙が 1 枚しか無い: {:?}", this.page_papers);
            let direction: Vec<bool> = this.page_papers.iter().map(|q| q.width_mm > q.height_mm).collect();
            assert!(!direction[0], "1 枚目が横になっている: {:?}", this.page_papers[0]);
            assert!(direction[1..].iter().any(|b| *b), "横の節が縦のまま: {:?}", this.page_papers);
            // 2 枚目の上端は、1 枚目の紙の高さ(と隙間)だけ下
            let gap_between = this.page_tops[1] - this.page_tops[0];
            assert!(
                (gap_between - (this.page_papers[0].height_mm + this.fold_gap_mm)).abs() < 0.5,
                "2 枚目の上端が 1 枚目の紙の高さで積まれていない: {gap_between}"
            );
        });
    }

    /// **用紙が変わる所で紙の束に分かれ、タブで飛べる。**
    ///
    /// 文書は 1 つのままです(`doc.blocks` は分けません)。束は
    /// 「どこを見るか」の指定で、押すとその束の先頭の頁へ送ります。
    #[gpui::test]
    fn the_sections_split_where_the_document_breaks(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let is_vertical = typeset::PageSetup::default();
            let mut horizontal = is_vertical;
            std::mem::swap(&mut horizontal.w_mm, &mut horizontal.h_mm);
            let mut d = typeset::Document::plain("一枚目\n二枚目");
            if let Some(typeset::Block::Para(p)) = d.blocks.first_mut() {
                p.sect = Some(typeset::SectionBreak { raw: String::new(), page: is_vertical, continuous: false, hf: Default::default() });
            }
            d.page = Some(horizontal);
            this.doc = d;
            this.pg = horizontal;
            this.relayout();
            let g = this.sections();
            assert_eq!(g.len(), 2, "節が変わるのにセクションが 1 つのまま: {g:?}");
            assert_eq!(g[0].0, 0, "1 つめが 1 頁目から始まっていない: {g:?}");
            assert_eq!(g[1].0, 1, "2 つめが 2 頁目から始まっていない: {g:?}");
            // タブを押したときと同じ送り
            this.scroll_to_page(g[1].0);
            assert!(
                (this.scroll_mm - this.page_tops[1]).abs() < 0.01,
                "2 つめの先頭へ送れていない: {} / {}",
                this.scroll_mm,
                this.page_tops[1]
            );
        });
    }

    /// **用紙が同じでも、節が変われば別のセクション。** 事業計画書の型紙
    /// `e22e6b47` は表紙と目次に頁番号を付けないので、そこで節が変わります
    /// (`w:pgNumType`、ECMA-376 17.6.12)。用紙で区切っていた頃は、表紙と
    /// 目次と本文が 1 つのタブに入っていました
    #[gpui::test]
    fn a_section_break_on_the_same_paper_makes_its_own_tab(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let is_vertical = typeset::PageSetup::default();
            let mut d = typeset::Document::plain("表紙\n目次\n本文");
            for i in [0usize, 1] {
                if let Some(typeset::Block::Para(p)) = d.blocks.get_mut(i) {
                    p.sect = Some(typeset::SectionBreak {
                        raw: String::new(), page: is_vertical, continuous: false, hf: Default::default() });
                }
            }
            d.page = Some(is_vertical);
            this.doc = d;
            this.pg = is_vertical;
            this.lay();
            let g = this.sections();
            assert_eq!(g.len(), 3, "同じ用紙の節がまとまってしまう: {g:?}");
            assert_eq!(g[1].0, 1, "2 つめが 2 頁目から始まっていない: {g:?}");
            // 画面はそのセクションの紙だけを見せる
            this.show_section(1);
            let (above, lower) = this.sect_span_mm();
            assert!(above > 0.0 && lower > above, "2 つめの範囲が取れない: {above} {lower}");
            assert!((this.scroll_mm - above).abs() < 0.01, "先頭へ送れていない");
        });
    }

    /// 節が 1 つの文書はセクションも 1 つ(タブを出さない)
    #[gpui::test]
    fn one_section_makes_one_tab(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.run_cmd("instable-go", cx);
            this.relayout();
            assert_eq!(this.sections().len(), 1, "セクションが 1 つでない");
        });
    }

    #[test]
    fn header_fields_survive_a_paper_change() {
        // set_page は pgSz/pgMar だけ作り替え、他は原文から引き継ぐ
        let raw = r#"<w:sectPr><w:headerReference r:id="rId8"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134"/></w:sectPr>"#;
        // set_page 内の引き継ぎと同じ処理を直接なぞる
        let mut out = String::new();
        let mut skip = false;
        for part in raw.split_inclusive('>') {
            let t = part.trim_start();
            if t.starts_with("<w:sectPr") || t.starts_with("</w:sectPr") {
                continue;
            }
            if t.starts_with("<w:pgSz") || t.starts_with("<w:pgMar") {
                skip = !part.trim_end().ends_with("/>");
                continue;
            }
            if skip {
                continue;
            }
            out.push_str(part);
        }
        assert!(out.contains("headerReference"), "ヘッダーの参照が落ちた: {out}");
        assert!(!out.contains("pgSz"), "古い用紙が残った: {out}");
    }
}

#[cfg(test)]
mod lock_tests {
    use crate::*;

    #[test]
    fn lock_location_and_prior_holder_detection() {
        let dir = std::env::temp_dir().join(format!("jolock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("文書.docx");
        std::fs::write(&doc, b"x").unwrap();
        let lp = lock_path_for(&doc);
        assert!(lp.file_name().unwrap().to_string_lossy().starts_with(".~lock."),
            "LibreOffice と同じ場所でない: {lp:?}");
        // 先客のロック
        std::fs::write(&lp, "花子@dev2,;").unwrap();
        assert_eq!(foreign_lock(&doc).as_deref(), Some("花子@dev2"), "先客が見えない");
        // 自分のロックは先客と見ない
        std::fs::write(&lp, format!("{},;", lock_identity())).unwrap();
        assert_eq!(foreign_lock(&doc), None, "自分を先客と見た");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod track_tests {
    use crate::*;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn changed_and_added_paragraphs_are_detected() {
        let base = v(&["一", "二", "三"]);
        let cur = v(&["一", "二を直した", "追加", "三"]);
        let (marks, deleted) = track_diff(&base, &cur);
        assert_eq!(marks[0], PMark::Same);
        assert_eq!(marks[1], PMark::Changed(1), "変わった段落が組みにならない");
        assert_eq!(marks[2], PMark::New, "増えた段落が新規にならない");
        assert_eq!(marks[3], PMark::Same);
        assert!(deleted.is_empty());
    }

    #[test]
    fn a_deleted_paragraph_attaches_before_the_next_one() {
        let base = v(&["一", "二", "三"]);
        let cur = v(&["一", "三"]);
        let (marks, deleted) = track_diff(&base, &cur);
        assert_eq!(marks, vec![PMark::Same, PMark::Same]);
        assert_eq!(deleted, vec![(1, 1)], "消えた段落の場所が違う");
    }

    #[test]
    fn the_character_diff_keeps_the_common_head_and_tail() {
        let (pre, del, ins, suf) = split_diff("防火戸の仕様", "防火ドアの仕様");
        assert_eq!((pre.as_str(), del.as_str(), ins.as_str(), suf.as_str()),
            ("防火", "戸", "ドア", "の仕様"));
        let (pre, del, ins, suf) = split_diff("同じ", "同じ");
        assert_eq!((pre.as_str(), del.as_str(), ins.as_str(), suf.as_str()),
            ("同じ", "", "", ""));
    }
}

#[cfg(test)]
mod word_tests {
    use crate::*;

    #[test]
    fn english_stops_at_spaces_and_word_boundaries() {
        let t = "hello world  foo";
        assert_eq!(word_boundary(t, 0, true), 6, "次の語の頭に行かない");
        assert_eq!(word_boundary(t, 6, true), 13);
        assert_eq!(word_boundary(t, 13, false), 6, "前の語の頭に戻らない");
        assert_eq!(word_boundary(t, 6, false), 0);
        assert_eq!(word_boundary(t, t.len(), true), t.len(), "末尾で止まらない");
    }

    #[test]
    fn japanese_stops_at_a_change_of_character_kind() {
        // The rule without the reading dictionary; with it the words come from the dictionary
        if lang::ja::yomi::global().is_some() {
            eprintln!("the reading dictionary is installed: skipped");
            return;
        }
        // 漢字の連なり→ひらがな→カタカナ→英数、の境で切れる
        let t = "防火戸のカタログをPDFで";
        let b = |s: &str| t.find(s).unwrap();
        assert_eq!(word_boundary(t, 0, true), b("の"), "漢字の連なりを1語にしない");
        assert_eq!(word_boundary(t, b("の"), true), b("カタログ"));
        assert_eq!(word_boundary(t, b("カタログ"), true), b("を"),
            "カタカナの連なりが1語にならない");
        assert_eq!(word_boundary(t, b("PDF"), false), b("を"));
    }

    #[test]
    fn japanese_stops_at_the_words_of_the_dictionary() {
        if !lang::ja::yomi::global().is_some_and(|y| y.has_pos()) {
            eprintln!("the reading dictionary is not installed: skipped");
            return;
        }
        let t = "報告書を読む";
        let b = |s: &str| t.find(s).unwrap();
        assert_eq!(word_boundary(t, 0, true), b("を"));
        assert_eq!(word_boundary(t, b("を"), true), b("読"));
        assert_eq!(word_boundary(t, b("読"), true), t.len(), "読む is one word");
        assert_eq!(word_boundary(t, t.len(), false), b("読"));
        assert_eq!(word_boundary(t, b("読"), false), b("を"));
    }

    #[test]
    fn does_not_break_at_the_edges() {
        assert_eq!(word_boundary("", 0, true), 0);
        assert_eq!(word_boundary("", 0, false), 0);
        assert_eq!(word_boundary("あ", 0, false), 0);
    }
}

#[cfg(test)]
mod image_px_tests {
    use crate::*;

    #[test]
    fn reads_png_pixel_dimensions() {
        // 署名 + IHDR(幅640, 高さ480)
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        b.extend_from_slice(&[0, 0, 0, 13]);
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&640u32.to_be_bytes());
        b.extend_from_slice(&480u32.to_be_bytes());
        assert_eq!(image_px(&b), Some((640, 480)));
    }

    #[test]
    fn reads_jpeg_pixel_dimensions() {
        // SOI + APP0(空) + SOF0(高さ300, 幅200)
        let mut b = vec![0xFF, 0xD8];
        b.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x02]); // APP0 長さ2(中身なし)
        b.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
        b.extend_from_slice(&300u16.to_be_bytes()); // 高さ
        b.extend_from_slice(&200u16.to_be_bytes()); // 幅
        b.extend_from_slice(&[0x03, 0x01, 0x01, 0x00]);
        assert_eq!(image_px(&b), Some((200, 300)), "SOF0 の(幅, 高さ)が読めない");
    }

    #[test]
    fn a_non_image_is_refused() {
        assert_eq!(image_px(b"not an image"), None);
    }
}

/// Does the caption prefix **come from the same template on the writing side and on
/// the searching side**?
///
/// The number is written by `ui::tf!("figure", n)`, while deciding the next number and
/// building the list of figures both match on the head of a paragraph. The template is
/// translated, so a literal prefix written on the searching side never matches outside
/// Japanese: every figure stays at number 1 and the list comes out empty (found on
/// 2026-08-10). Both sides now go through [`crate::caption_head`], so this test only
/// watches that the two agree.
#[cfg(test)]
mod caption_head_tests {
    #[test]
    fn caption_insert_and_search_text_come_from_the_same_template() {
        let head = crate::caption_head();
        assert!(!head.is_empty(), "頭が空だと strip_prefix が全段落に当たる");
        let label = ui::tf!("figure", 7);
        assert!(
            label.starts_with(head),
            "貼る字「{label}」が探す頭「{head}」で始まらない — 番号を数え直せない"
        );
        assert_eq!(
            label.strip_prefix(head).map(|r| r.trim().parse::<usize>()),
            Some(Ok(7)),
            "頭を外した残りが番号として読めない"
        );
    }

    /// In Japanese the prefix stays as it was, so that documents made before can be read
    #[test]
    fn the_japanese_prefix_is_unchanged() {
        if ui::language() == "ja" {
            assert_eq!(crate::caption_head(), "図 ");
        }
    }
}

/// 画面の脚注が**紙と同じ割り当て**になっているか。
///
/// 画面は長らく `paper::paginate`(頁の位置だけ)を別に呼んでいた。
/// 脚注はその頁の本文の底を上げるので、別々に数えると
/// **画面と PDF で脚注の出る頁が食い違う**。同じ `paginate_full` から
/// 受け取っていることを、値そのもので突き合わせる。
/// **現物には依らせない**(corpus は取り直す物なので、型紙は手で組む)
#[cfg(test)]
mod screen_note_tests {
    use crate::*;

    fn doc_with_footnote() -> Document {
        let text = |t: &str| typeset::Run {
            text: t.into(), size_pt: None, font: None, fmt: Default::default() };
        let mark = typeset::Run {
            text: String::new(), size_pt: None, font: None,
            fmt: typeset::CharFormat {
                footnote: Some(typeset::FootnoteRef { id: "2".into(), endnote: false }),
                ..Default::default() } };
        let long_text = "いろはにほへとちりぬるを。".repeat(120);
        let mut d = Document::plain("");
        d.blocks = vec![typeset::Block::Para(typeset::Paragraph {
            runs: vec![text(&long_text), mark],
            line_spacing: 1.0,
            ..Default::default()
        })];
        d.footnotes = vec![typeset::Footnote {
            id: "2".into(), endnote: false,
            paragraphs: vec![typeset::Paragraph {
                runs: vec![text("これは脚注の文章。")],
                line_spacing: 1.0,
                ..Default::default() }],
            added: false, edited: false,
        }];
        d
    }

    #[gpui::test]
    fn footnotes_land_on_the_same_page_on_screen_and_on_paper(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.doc = doc_with_footnote();
            this.relayout();

            assert!(!this.page.notes.is_empty(), "脚注が組まれていない");
            // 画面が持っている割り当てと、紙が出す割り当てが同じであること
            let paper = paper::paginate_full(&this.page, paper::Paper::from_page(&this.pg));
            assert_eq!(this.page_notes, paper.notes,
                "画面と紙で脚注の割り当てが違う");
            assert_eq!(this.page_offsets, paper.offsets,
                "画面と紙で頁の切れ目が違う");
            assert!(this.page_notes.iter().any(|v| !v.is_empty()),
                "どの頁にも脚注が付いていない");
        });
    }

    /// In the spread the notes of a page stand at the corner of their own page: the left edge of
    /// the page at the right is past the first page's width, and the notes are drawn from
    /// `page_corner` (the same corner as the header lines of the page)
    #[gpui::test]
    fn the_notes_of_the_page_at_the_right_of_the_spread_stand_at_its_corner(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let mut d = doc_with_footnote();
            // Two pages: the mark is at the end of the second one
            if let typeset::Block::Para(p) = &mut d.blocks[0] {
                p.runs[0].text = "いろはにほへとちりぬるを。".repeat(150);
            }
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            this.run_cmd("multipage", cx);
            assert!(this.multipage);
            let with_notes: Vec<usize> = this.page_notes.iter().enumerate().filter(|(_, v)| !v.is_empty()).map(|(k, _)| k).collect();
            assert!(!with_notes.is_empty(), "no page holds the note");
            for k in 0..this.page_offsets.len() {
                let (left, top, q) = this.page_corner(k);
                assert_eq!((left, top), (this.page_lefts[k], this.page_tops[k]));
                assert_eq!(q.height_mm, this.page_papers[k].height_mm);
            }
            // The second page is at the right of the first one, not under it
            assert!(this.page_corner(1).0 > this.pg.w_mm && this.page_corner(1).1 == 0.0, "{:?}", this.page_corner(1));
            assert!(with_notes.iter().any(|k| this.page_corner(*k).0 > 0.0), "{with_notes:?}");
        });
    }

    /// 脚注が無ければ今までどおり(画面の割り当ても空)
    #[gpui::test]
    fn no_footnotes_leaves_the_screen_empty_too(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.doc = Document::plain("本文だけ");
            this.relayout();
            assert!(this.page.notes.is_empty(), "脚注が無いのに組まれた");
            assert!(this.page_notes.iter().all(|v| v.is_empty()),
                "脚注が無いのに頁に付いた");
        });
    }
}


/// 脚注にする操作の取り消し。
///
/// **前は戻せなかった。** 取り消しが `Editor` の平文しか見ておらず、
/// 字を模型(注)へ移すこの操作は巻き戻せなかった。文書ごとの取り消しに
/// 繋いだので(2026-08-13)、いまは本文も注も一手で戻る。
///
/// **Ctrl+Z の道(`undo_step`)で見る。** 前はここが `ed.undo()` を見ていて、
/// 繋ぎ換えても**落ちなかった** — 下の層を見ていたので、直った瞬間に
/// 気づけなかった。使い手の押す道で見る
#[cfg(test)]
mod footnote_undo_tests {
    use crate::*;

    /// The ribbon / title bar "undo" and "redo" take the same path as Ctrl+Z
    /// and Ctrl+Y (the document snapshots). They used to call the editor's own
    /// text history, which does not know a look put on the text.
    #[gpui::test]
    fn the_ribbon_undo_and_redo_are_the_ones_of_the_keys(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.doc = Document::plain("あいうえお");
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            this.ed.move_to(0, false);
            this.ed.move_to(6, true);
            this.run_cmd("bold", cx);
            assert!(this.doc.char_format_at(0..3).bold, "bold was not put on");
            this.run_cmd("undo", cx);
            assert!(!this.doc.char_format_at(0..3).bold, "the ribbon undo did not revert the look");
            this.run_cmd("redo", cx);
            assert!(this.doc.char_format_at(0..3).bold, "the ribbon redo did not bring it back");
        });
    }

    /// Furigana from the dictionary is one undo step (the readings are given here, so the
    /// test does not need the reading dictionary).
    #[gpui::test]
    fn furigana_from_the_dictionary_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.doc = Document::plain("漢字と日本");
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            let cands = vec![
                ui::furigana::Suggestion { base: "漢字".into(), at: 0, readings: vec!["かんじ".into()] },
                ui::furigana::Suggestion { base: "日本".into(), at: 9, readings: vec!["にほん".into(), "にっぽん".into()] },
            ];
            this.apply_furigana(0, &cands);
            assert_eq!(this.doc.char_format_at(0..6).ruby.as_deref(), Some("かんじ"));
            assert_eq!(this.doc.char_format_at(9..15).ruby.as_deref(), Some("にほん"));
            this.undo_step();
            assert_eq!(this.doc.char_format_at(0..6).ruby, None, "one Ctrl+Z did not take the first one off");
            assert_eq!(this.doc.char_format_at(9..15).ruby, None, "one Ctrl+Z did not take the second one off");
        });
    }

    #[gpui::test]
    fn a_footnote_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.doc = Document::plain("あいうえお");
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            // 1手打っておく(打鍵の道は before_edit を通る)
            this.before_edit(true);
            this.ed.insert("か");
            this.on_edited();
            assert_eq!(this.doc.body_text(), "あいうえおか");

            this.ed.move_to(3, false);
            this.ed.move_to(9, true);
            this.run_cmd("footnote", cx);
            assert_eq!(this.doc.body_text(), "あえおか", "字が注へ移っていない");
            assert_eq!(this.doc.footnotes.len(), 1);

            // **戻せる**(2026-08-13、文書ごとの取り消しに繋いだ)
            this.undo_step();
            assert_eq!(this.doc.body_text(), "あいうえおか", "脚注が取り消せない");
            assert!(this.doc.footnotes.is_empty(), "本文は戻ったのに注が残った");
            // やり直しも効く
            this.redo_step();
            assert_eq!(this.doc.body_text(), "あえおか");
            assert_eq!(this.doc.footnotes.len(), 1);
        });
    }

    /// Without a selection the mark goes in at the caret, and the caret into the note. One step of
    /// Undo takes it back, and the typing before it stays in the history
    #[gpui::test]
    fn no_selection_puts_a_mark_at_the_caret(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.doc = Document::plain("あいうえお");
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            this.before_edit(true);
            this.ed.insert("か");
            this.on_edited();
            this.ed.move_to(3, false); // 選択なし
            this.run_cmd("footnote", cx);
            assert_eq!(this.doc.footnotes.len(), 1, "カーソルの所に注ができない");
            assert_eq!(this.doc.body_text(), "あいうえおか", "本文が変わった");
            assert_eq!(this.note_here(), Some(0), "the caret is not in the note");
            this.undo_step();
            assert!(this.doc.footnotes.is_empty(), "注が戻らない");
            assert_eq!(this.doc.body_text(), "あいうえおか");
            this.undo_step();
            assert_eq!(this.doc.body_text(), "あいうえお", "前の打鍵の履歴が壊れた");
        });
    }
}

/// **文書ごとの取り消し。**
///
/// 前は「平文の取り消し(`Editor`)」と「マクロ用に文書を1枚控える」の
/// 二本立てで、**書式を変える操作はどちらにも乗っていなかった** —
/// 太字も揃えも Ctrl+Z で戻らなかった(2026-08-13 に測って分かった)。
/// 一本にまとめ、打鍵も書式も同じ山へ積む。
#[cfg(test)]
mod doc_undo_tests {
    use crate::*;

    fn opens(cx: &mut gpui::TestAppContext) -> gpui::Entity<Writer> {
        cx.update(|cx| cx.new(|cx| Writer::new(None, cx)))
    }
    fn bold(w: &Writer) -> bool {
        w.doc.paragraphs().next().unwrap().runs.iter().any(|r| r.fmt.bold)
    }

    #[gpui::test]
    fn bold_can_be_undone(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, cx| {
            this.doc = Document::plain("あいうえお");
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            this.ed.move_to(0, false);
            this.ed.move_to(9, true);
            this.run_cmd("bold", cx);
            assert!(bold(this), "太字がかかっていない");

            this.undo_step();
            assert!(!bold(this), "取り消しても太字のまま");

            this.redo_step();
            assert!(bold(this), "やり直しても太字が戻らない");
        });
    }

    /// **一本の履歴。** 打鍵と書式が同じ山に積まれ、新しい順に戻る。
    /// 二本立てのままだと「打ってから太字」の後の Ctrl+Z が
    /// 打鍵のほうを戻してしまい、使い手に順が読めない
    #[gpui::test]
    fn typing_and_formatting_undo_in_the_same_order(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, cx| {
            this.doc = Document::plain("あいうえお");
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();

            // 1手目: 打鍵
            this.before_edit(true);
            this.ed.move_to(15, false);
            this.ed.insert("か");
            this.on_edited();
            assert_eq!(this.doc.body_text(), "あいうえおか");

            // 2手目: 太字
            this.ed.move_to(0, false);
            this.ed.move_to(9, true);
            this.run_cmd("bold", cx);
            assert!(bold(this));

            // 戻す → **新しい順**。まず太字が外れ、字は残る
            this.undo_step();
            assert!(!bold(this), "先に打鍵が戻った(順が違う)");
            assert_eq!(this.doc.body_text(), "あいうえおか", "字まで戻った");

            // もう一手 → 打鍵が戻る
            this.undo_step();
            assert_eq!(this.doc.body_text(), "あいうえお", "打鍵が戻らない");

            // やり直しは逆順
            this.redo_step();
            assert_eq!(this.doc.body_text(), "あいうえおか");
            this.redo_step();
            assert!(bold(this), "やり直しで太字が戻らない");
        });
    }

    /// 続けて打った分は**1手にまとめる**(1字ごとに戻らない)
    #[gpui::test]
    fn consecutive_typing_collapses_into_one_step(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, _cx| {
            this.doc = Document::plain("");
            this.ed = Editor::new("");
            this.relayout();
            for c in ["あ", "い", "う"] {
                this.before_edit(true);
                this.ed.insert(c);
                this.on_edited();
            }
            assert_eq!(this.doc.body_text(), "あいう");
            this.undo_step();
            assert_eq!(this.doc.body_text(), "", "続けた打鍵が1手になっていない");
        });
    }

    /// 戻したあとに打つと、やり直しの先は捨てる(枝分かれしない)
    #[gpui::test]
    fn typing_after_an_undo_clears_the_redo(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, cx| {
            this.doc = Document::plain("あ");
            this.ed = Editor::new("あ");
            this.relayout();
            this.ed.move_to(0, false);
            this.ed.move_to(3, true);
            this.run_cmd("bold", cx);
            this.undo_step();
            assert!(!bold(this));
            // ここで別の一手
            this.before_edit(true);
            this.ed.move_to(3, false);
            this.ed.insert("い");
            this.on_edited();
            this.redo_step();
            assert!(!bold(this), "捨てたはずのやり直しが効いた");
            assert_eq!(this.doc.body_text(), "あい");
        });
    }
}




/// **文書を変える命令は、押した一手で戻せる。**
///
/// 「押せるのに何も起きない」を `wiring_tests` が止めるのと同じ形で、
/// 「変えたのに戻せない」をここで止める。命令を足したときに控えを
/// 入れ忘れても、この試験が落ちる。
///
/// 実際に2つ見つけた(2026-08-13): **脚注**と**縦書き**。どちらも
/// 文書を変えるのに控えを取っていなかった。
#[cfg(test)]
mod undo_coverage_tests {
    use crate::*;

    /// 文書の姿を1本の字にする(戻ったかを見るための指紋)。
    /// **見る欄が足りないと、戻っていなくても気づけない** — 縦書きは
    /// 最初この指紋に入っておらず、取りこぼしを隠していた
    fn sig(w: &Writer) -> String {
        let mut out = String::new();
        out.push_str(&w.doc.body_text());
        out.push_str(&format!("|blocks={} notes={} vert={} ",
            w.doc.blocks.len(), w.doc.footnotes.len(), w.doc.vertical as u8));
        for p in w.doc.paragraphs() {
            out.push_str(&format!(
                "[a={:?} l={:?} i={} s={:.2} st={:?} pb={}",
                p.align, p.list, p.indent, p.line_spacing, p.style,
                p.page_break_before as u8));
            for r in &p.runs {
                out.push_str(&format!(
                    " (b{} i{} u{} s{} sup{} sub{} sz{:?} c{:?} h{:?} fn{})",
                    r.fmt.bold as u8, r.fmt.italic as u8, r.fmt.underline as u8,
                    r.fmt.strike as u8, r.fmt.superscript as u8, r.fmt.subscript as u8,
                    r.size_pt, r.fmt.color, r.fmt.highlight, r.fmt.footnote.is_some() as u8));
            }
            out.push(']');
        }
        out.push_str(&format!("|pg={:?}", w.doc.page));
        out
    }

    /// 試験の形を整える。**前の命令が開いた欄は閉じる** — 欄が開いていると
    /// 控えを取らない約束なので、閉じ忘れると「戻せない」が全部に伝染する
    /// (最初これで 33 件が偽の赤になった)
    fn restart(this: &mut Writer) {
        // **docx を開いた状態で見ます。** adoc 形式では見た目のボタンが
        // スタイルの面へ案内するだけで文書を変えないので、戻せるかを見るのは
        // こちら(2026-08-17、新規を adoc にしたときに合わせた)
        this.native = false;
        this.rp_open = false;
        this.doc = Document::plain("あいうえお\nかきくけこ");
        this.ed = Editor::new(&this.doc.body_text());
        this.pg = Default::default();
        this.undo_stack.clear();
        this.redo_stack.clear();
        this.target = Target::Body;
        this.pw_open = false; this.file_field = None; this.find_open = false;
        this.hf_edit = None; this.cmt_edit = false; this.wm_edit = false;
        this.bm_open = false; this.url_open = false; this.fm_field = None;
        this.rb_open = false; this.sd_open = false;
        this.chat_open = false; this.tool = None;
        this.relayout();
        this.ed.move_to(0, false);
        this.ed.move_to(9, true);
    }

    /// 押さない命令と、その理由。**一覧を手で持たない**ので、
    /// ここに無い命令は全部試される — 命令を足したら自動で見張りに入る
    fn do_not_press(id: &str) -> bool {
        // 窓を開ける物(試験では返ってこない)。理由は menu_run_tests と同じ
        super::menu_run_tests::DIALOG.contains(&id)
            // Needs the reading dictionary file, so its result depends on the machine; see
            // `furigana_works_from_the_dictionary_without_a_target`
            || id == "ai-furigana"
            // 外の世界に出る物
            || id.starts_with("plug-")
            // 取り消しそのもの・クリップボード・校正
            || matches!(id, "undo" | "redo" | "copy" | "cut" | "paste" | "spell")
    }

    #[gpui::test]
    fn commands_that_change_the_document_undo_in_one_step(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let mut seen = 0usize;
        for id in Writer::HANDLED.iter().filter(|i| !do_not_press(i)) {
            w.update(cx, |this, cx| {
                restart(this);
                let before = sig(this);
                this.run_cmd(id, cx);
                if sig(this) == before {
                    return; // この形では文書を変えない命令(欄を開くだけ等)
                }
                seen += 1;
                this.undo_step();
                assert_eq!(sig(this), before,
                    "「{id}」が一手で戻らない(控えを取っていない)");
            });
        }
        // **数えておく。** 形が壊れて「どれも文書を変えない」になったら、
        // 中身が空でも緑になってしまう。
        // **39 になったのは 2026-08-25** — 表の挿入と日付の挿入が、
        // 押すとマス目や一覧が開くだけの形になり、その場では文書を変えなく
        // なったためです(挿すのは `instable-go` と一覧から選んだとき)。
        // **38 になったのは 2026-09-02** — 区切りも一覧を開くだけになった
        // (ページ / 節 を一覧から選ぶ。Ctrl+Enter は直に改ページ)。
        // **33 になったのは 2026-09-03** — 余白・向き・用紙・段組み・
        // ハイフネーションも一覧から選ぶ形になった
        // 32 since 2026-12-22: the multilevel list button only opens its gallery now, as in Euro-Office
        // 31 since 2026-12-22: the line spacing button only opens its list, as in Euro-Office
        assert!(seen >= 31, "文書を変える命令が {seen} 件しか無い — 試験の形が壊れている");
    }

    /// やり直しも効く(戻すだけで進めないと片道になる)
    #[gpui::test]
    fn an_undone_step_can_be_redone(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        for id in Writer::HANDLED.iter().filter(|i| !do_not_press(i)) {
            w.update(cx, |this, cx| {
                restart(this);
                let before = sig(this);
                this.run_cmd(id, cx);
                let after = sig(this);
                if after == before {
                    return;
                }
                this.undo_step();
                this.redo_step();
                assert_eq!(sig(this), after, "「{id}」がやり直せない");
            });
        }
    }
}




/// 印刷モード(紙を1枚ずつ積む)。
///
/// **見た目は私には確かめられない**(この機械では GPUI が起動しない)。
/// ここで守れるのは数字だけ — 画面が使う紙が紙(PDF)と同じであること、
/// 字がその頁の紙の中に収まっていること。
#[cfg(test)]
mod paged_view_tests {
    use crate::*;

    fn opens(cx: &mut gpui::TestAppContext) -> gpui::Entity<Writer> {
        cx.update(|cx| cx.new(|cx| Writer::new(None, cx)))
    }

    #[gpui::test]
    fn the_paper_changes_per_section(cx: &mut gpui::TestAppContext) {
        let f = std::path::PathBuf::from("/mnt/hdd2/officework/docx-corpus/all3.docx");
        if !f.exists() {
            return;
        }
        let w = opens(cx);
        w.update(cx, |this, _| {
            this.open(f);
            this.relayout();
            let sizes: Vec<(f32, f32)> = this.page_papers.iter()
                .map(|q| (q.width_mm.round(), q.height_mm.round())).collect();
            assert!(sizes.len() >= 2, "頁が2つ以上無い: {sizes:?}");
            assert_ne!(sizes[0], sizes[1], "頁ごとに紙が変わっていない: {sizes:?}");
            // The column is as wide as the widest paper of the section shown, so that every
            // section's pages are centred by their own width
            for (gi, (first, last)) in this.sections().into_iter().enumerate() {
                this.sect_view = gi;
                let widest = sizes[first..=last.min(sizes.len() - 1)].iter().map(|s| s.0).fold(0.0f32, f32::max);
                assert!((this.paper_w_mm() - widest).abs() <= 0.5,
                    "section {gi}: column {} for paper {widest}", this.paper_w_mm());
            }
        });
    }

    #[gpui::test]
    fn the_paper_per_page_matches_on_screen_and_on_paper(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, _| {
            this.doc = Document::plain(&"いろはにほへとちりぬるを。".repeat(400));
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            let paper_list = paper::paginate_full(&this.page, paper::Paper::from_page(&this.pg));
            assert_eq!(this.page_papers.len(), paper_list.papers.len(), "頁の数が違う");
        });
    }

    #[gpui::test]
    fn text_stays_inside_that_pages_paper(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, _| {
            this.doc = Document::plain(&"いろはにほへとちりぬるを。".repeat(400));
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            assert!(this.page_tops.len() >= 3, "頁が足りず試験にならない");
            let looked = this.page.lines.iter().filter(|l| !l.cells.is_empty()).count();
            assert!(looked > 0, "行が無い");
            for l in this.page.lines.iter().filter(|l| !l.cells.is_empty()) {
                let k = this.page_tops.iter().rposition(|t| l.y_mm >= *t - 0.01).unwrap_or(0);
                let top = this.page_tops[k];
                let h = this.page_papers.get(k).map(|q| q.height_mm).unwrap_or(this.pg.h_mm);
                assert!(l.y_mm >= top - 0.5 && l.y_mm <= top + h + 0.5,
                    "字が紙の外: y={} 頁{k} は {top}..{}", l.y_mm, top + h);
            }
        });
    }

    /// The row boundary where a table breaks is a rule on the screen's page before the break too:
    /// the dashed "hidden table borders" are drawn where no rule lies along a cell edge, and the
    /// foot of the last row on a page used to have none
    #[gpui::test]
    fn the_foot_of_a_table_fragment_has_a_rule_on_the_screen(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, _| {
            let mut src = String::from("| Item | Qty |\n|---|---|\n");
            for i in 1..=70 {
                src.push_str(&format!("| item {i} | {} |\n", i * 3));
            }
            this.set_doc(typeset::md::read(&src));
            this.relayout();
            assert!(this.page_tops.len() >= 2, "the table fits on one page");
            // the last cell box that stands on the first page
            let first_end = this.page_tops[1] - 1.0;
            let last = this.page.cell_boxes.iter().filter(|b| b.top_mm < first_end).max_by(|a, b| a.top_mm.total_cmp(&b.top_mm)).expect("cell box");
            let foot = last.top_mm + last.h_mm;
            assert!(
                this.page.rules.iter().any(|r| (r.at[1] - foot).abs() < 0.6 && (r.at[3] - foot).abs() < 0.6),
                "no rule along the foot of the last row of the first page"
            );
        });
    }

    /// **挿した絵は一度だけ描かれる。** 組版は images(読み込んだ絵)と
    /// images_new(このアプリで足した絵)の**両方**を描くので、足すときに
    /// 両方へ入れると画面と紙で二重になる — 2026-08-13 に数式で踏み、
    /// 画像の挿入にも同じ形があった(7feb1e6)。両方の道をここで縛る
    #[gpui::test]
    fn an_inserted_picture_is_drawn_once(cx: &mut gpui::TestAppContext) {
        // 1x1 の PNG(この試験のためだけ。読めればよい)
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D,
            0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00,
            0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
            0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
            0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let dir = std::env::temp_dir().join("aiseed-office-image-test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("ten.png");
        std::fs::write(&p, PNG).unwrap();

        let w = opens(cx);
        w.update(cx, |this, _| {
            this.set_doc(Document::plain("本文"));
            this.insert_image(&p);
            // 模型の側: 足した絵は images_new にだけ居る
            let (old, new) = this
                .doc
                .paragraphs()
                .map(|q| (q.images.len(), q.images_new.len()))
                .fold((0usize, 0usize), |a, b| (a.0 + b.0, a.1 + b.1));
            assert_eq!(new, 1, "足した絵が images_new に無い");
            assert_eq!(old, 0, "足した絵を images にも入れている(二重描画の元)");
            // 組版の側: 紙に出るのは一度だけ
            this.relayout();
            assert_eq!(this.page.images.len(), 1,
                "紙に {} 回描かれた(一度であるべき)", this.page.images.len());
        });
        let _ = std::fs::remove_file(&p);
    }

    /// **紙は1枚ずつ積んで見せるのが普通の表示**(2026-09-02。前は
    /// 「印刷レイアウト」の切り替えでした)。見開きと縦書きだけが1枚の長い紙
    #[gpui::test]
    fn sheets_are_the_normal_view(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, cx| {
            assert!(this.sheets(), "既定が紙を積む表示になっていない");
            assert!(!this.page_tops.is_empty(), "紙の位置が無い");
            this.run_cmd("multipage", cx);
            assert!(this.multipage && !this.sheets(), "見開きで紙を積む表示が下りない");
            this.run_cmd("multipage", cx);
            assert!(this.sheets(), "見開きを閉じても戻らない");
            this.doc.vertical = true;
            this.relayout();
            assert!(!this.sheets(), "縦書きなのに紙を積んだ");
        });
    }

    /// **用紙の設定はカーソルのある節に効く**(2026-09-02)。節が1つなら文書全体
    #[gpui::test]
    fn paper_settings_apply_to_the_section_at_the_caret(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, cx| {
            // 2段落目から新しい節(次のページから)
            let second = this.ed.text().find('\n').unwrap() + 1;
            this.ed.move_to(second, false);
            this.insert_break("section");
            let ps: Vec<&typeset::Paragraph> = this.doc.paragraphs().collect();
            let sb = ps[0].sect.as_ref().expect("1段落目に節の印が無い");
            assert!(!sb.continuous);
            assert!(sb.raw.contains("<w:pgSz"), "新しい節の sectPr が空: {}", sb.raw);
            // 2段落目(最後の節)で横向きにする → 文書の用紙が変わり、1つ目の節は変わらない
            this.choose_list("pageorient", "landscape", cx);
            assert!(this.pg.w_mm > this.pg.h_mm, "文書末の節が横になっていない");
            let sb = this.doc.paragraphs().next().unwrap().sect.as_ref().unwrap();
            assert!(sb.page.w_mm < sb.page.h_mm, "前の節まで横になった");
            // 1段落目(最初の節)で B5 にする → その節だけ変わる
            this.ed.move_to(0, false);
            this.choose_list("pagesize", "B5", cx);
            let sb = this.doc.paragraphs().next().unwrap().sect.as_ref().unwrap();
            assert_eq!(sb.page.w_mm, 176.0, "最初の節が B5 になっていない: {:?}", sb.page);
            assert!(sb.raw.contains("w:w=\"9978\""), "節の sectPr に寸法が書けていない: {}", sb.raw);
            assert!(this.pg.w_mm > this.pg.h_mm && this.pg.h_mm == 210.0, "文書末の節まで変わった: {:?}", this.pg);
            // 紙が節ごとに違うので、画面の紙も2枚以上・幅が違う
            assert!(this.page_papers.len() >= 2, "節で頁が割れていない");
        });
    }

    /// リボンの「区切り」は一覧を開き、選ぶと入る(配線の確かめ)
    #[gpui::test]
    fn the_breaks_button_opens_a_list_and_a_pick_inserts_the_break(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, cx| {
            this.run_cmd("pagebreak", cx);
            assert_eq!(this.open_list, Some("pagebreak"), "区切りの一覧が開かない");
            assert_eq!(this.n_items("pagebreak"), 6, "page, column, next page, continuous, even page, odd page");
            let second = this.ed.text().find('\n').unwrap() + 1;
            this.ed.move_to(second, false);
            this.choose_list("pagebreak", "section", cx);
            assert!(this.open_list.is_none(), "選んだのに一覧が閉じない");
            assert!(this.doc.paragraphs().next().unwrap().sect.is_some(), "節の印が付いていない");
            this.run_cmd("pagebreak", cx);
            this.choose_list("pagebreak", "page", cx);
            assert!(this.doc.paragraphs().nth(1).unwrap().page_break_before, "ページ区切りが付いていない");
        });
    }

    /// レイアウトの5つのボタンは一覧を開き、選んだ値がカーソルの節に入る
    #[gpui::test]
    fn the_layout_buttons_open_lists_and_a_pick_applies(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, cx| {
            for (id, n) in [("pagemargins", 5), ("pageorient", 2), ("pagesize", 21), ("columns", 6), ("hyphenation", 2)] {
                this.run_cmd(id, cx);
                assert_eq!(this.open_list, Some(id), "{id} の一覧が開かない");
                assert_eq!(this.n_items(id), n, "{id} の項目の数");
                this.run_cmd(id, cx);
                assert!(this.open_list.is_none(), "{id} をもう一度押しても閉じない");
            }
            this.choose_list("pagemargins", "wide", cx);
            assert_eq!((this.pg.left_mm, this.pg.top_mm), (50.8, 25.4), "広い余白にならない");
            this.choose_list("pagesize", "US Letter", cx);
            assert_eq!((this.pg.w_mm, this.pg.h_mm), (215.9, 279.4), "レターにならない");
            this.choose_list("pageorient", "landscape", cx);
            assert_eq!((this.pg.w_mm, this.pg.h_mm), (279.4, 215.9), "横にならない");
            this.choose_list("pagesize", "A4", cx);
            assert_eq!((this.pg.w_mm, this.pg.h_mm), (297.0, 210.0), "用紙を変えても向きが保たれない");
            this.choose_list("columns", "3", cx);
            assert_eq!(this.pg.cols(), 3, "3段にならない");
            this.choose_list("hyphenation", "off", cx);
            assert!(!this.doc.hyphenate, "ハイフネーションが切れない");
        });
    }

    /// 先頭の段落から節を始めると、空の段落を前に足してそこに印が付く。
    /// 「続き」の節は改ページしない
    #[gpui::test]
    fn a_section_at_the_first_paragraph_gets_an_empty_paragraph_before_it(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, _cx| {
            let n = this.doc.paragraphs().count();
            this.ed.move_to(0, false);
            this.insert_break("section-cont");
            assert_eq!(this.doc.paragraphs().count(), n + 1, "空の段落が足されていない");
            let first = this.doc.paragraphs().next().unwrap();
            assert!(first.runs.iter().all(|r| r.text.is_empty()), "先頭が空の段落でない");
            assert!(first.sect.as_ref().is_some_and(|s| s.continuous), "続きの節になっていない");
            assert!(this.ed.text().starts_with('\n'), "本文の字に改行が入っていない");
            assert!(!this.status.is_empty(), "何をしたか言っていない");
        });
    }

    /// 数式の口。**組むのは Python** なので、ここで見るのは配線と断り方だけ —
    /// 組んだ絵の良し悪しは実機と officework.tex の検査(test_tex.py)の持ち場
    #[gpui::test]
    fn the_equation_button_opens_the_panel(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, cx| {
            assert!(!this.eq_open, "はじめから開いている");
            this.run_cmd("insequation", cx);
            assert!(this.eq_open, "押してもパネルが開かない");
            assert!(this.eq_ed.text().is_empty(), "前の字が残っている");
            // 取りやめても何も置かない
            this.eq_open = false;
            let n: usize = this.doc.paragraphs().map(|p| p.images_new.len()).sum();
            assert_eq!(n, 0, "開いただけで絵を置いた");
        });
    }

    /// 空で Enter は**何も起きない**(空の絵を置かない)
    #[gpui::test]
    fn an_empty_equation_is_not_inserted(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, _| {
            this.set_doc(Document::plain("本文"));
            this.eq_open = true;
            this.eq_ed = Editor::new("   ");
            this.eq_commit();
            assert!(!this.eq_open, "パネルが閉じない");
            let n: usize = this.doc.paragraphs().map(|p| p.images_new.len()).sum();
            assert_eq!(n, 0, "空なのに絵を置いた");
        });
    }

    /// An equation that cannot be laid out **never just does nothing silently**.
    /// The reason is shown in the status bar.
    #[gpui::test]
    fn an_unlayoutable_equation_gives_a_reason(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, _| {
            this.set_doc(Document::plain("本文"));
            this.eq_open = true;
            this.eq_ed = Editor::new(r"\begin{tikzpicture}x\end{tikzpicture}");
            this.eq_commit();
            let n: usize = this.doc.paragraphs().map(|p| p.images_new.len()).sum();
            assert_eq!(n, 0, "組めないのに絵を置いた");
            assert!(!this.status.is_empty(), "断ったことを言っていない");
        });
    }

    /// **Web の形(区切り=なし)だけは紙に折らない。** 1枚の長い紙で、
    /// 頁の間隔は紙の高さより詰まる(2026-09-02 までは「編集モード」の
    /// 既定だった見え方。いまは普通の文書は紙を積む)
    #[gpui::test]
    fn the_web_form_does_not_fold_into_sheets(cx: &mut gpui::TestAppContext) {
        let w = opens(cx);
        w.update(cx, |this, _| {
            this.doc = Document::plain(&"いろはにほへとちりぬるを。".repeat(400));
            this.ed = Editor::new(&this.doc.body_text());
            this.native = true;
            this.tmpl.setting.br = typeset::theme::Break::None;
            this.relayout();
            assert!(!this.sheets(), "Web の形なのに紙を積んだ");
            assert!(this.page_tops.len() <= 1, "Web の形なのに紙を積んで折った: {:?}", this.page_tops);
        });
    }
}

/// リボンのボタンの印(▾=一覧 / …=小窓 / 無印=すぐ効く)の見張り
#[cfg(test)]
mod marker_tests {
    use crate::*;

    #[test]
    fn the_marked_lists_are_disjoint_and_exist_in_the_ribbon() {
        // ▾(一覧)と …(小窓)の両方に居る id は印が決められない。
        // リボンの表に無い id は印の付けようが無い
        let ribbon_ids: std::collections::HashSet<&str> = ui::ribbon::WRITER
            .iter()
            .flat_map(|t| t.cmds.iter().map(|c| c.id))
            .collect();
        for id in Writer::MENU_IDS {
            assert!(
                !Writer::DIALOG_IDS.contains(id),
                "{id} が一覧(▾)と小窓(…)の両方に居る"
            );
            assert!(ribbon_ids.contains(id), "{id}(▾)がリボンの表に無い");
        }
        for id in Writer::DIALOG_IDS {
            assert!(ribbon_ids.contains(id), "{id}(…)がリボンの表に無い");
        }
    }

    #[gpui::test]
    fn the_dialog_marked_button_raises_the_dialog_flag(cx: &mut gpui::TestAppContext) {
        // DIALOG_IDS(…)を1つずつ叩き、dialog_open() が真になる物の数の
        // 下限を見る。**1件ずつの強制はしない** — 前提の要る id
        // (form-name は記入欄の中でしか開かない)があるため。
        // 旗が立ったのに dialog_open() が偽なら、印と無効化がずれている
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let mut seen = 0;
            for id in Writer::DIALOG_IDS {
                this.set_doc(Document::plain("見出し\n本文の字。"));
                this.ed.select_all();
                this.run_cmd(id, cx);
                if this.dialog_open() {
                    seen += 1;
                }
                // 一覧が開いたら、それは … でなく ▾ の仲間
                assert!(
                    this.open_list.is_none(),
                    "{id}(…)が一覧を開いた — MENU_IDS の側では"
                );
                // 次の id のために全部畳む
                this.find_open = false;
                this.wm_edit = false;
                this.bm_open = false;
                this.cmt_edit = false;
                this.hist_open = false;
                this.pw_open = false;
                this.sd_open = false;
                this.rb_open = false;
                this.eq_open = false;
                this.chat_open = false;
            }
            // 10 件。暗号化を掛けるボタンを 2026-08-18 に、マクロの一覧を
            // 2026-11-24 に外して減った。検索のパネルは2026-12-08 に外した(リボンを止めない)
            // The chat is a panel beside the page and leaves the ribbon alone (2026-12-22)
            assert!(seen >= 8, "小窓が開いた命令が {seen} 件しかない — 見張りになっていない");
        });
    }

    #[gpui::test]
    fn the_search_panel_selects_the_first_hit_and_leaves_the_ribbon_alone(cx: &mut gpui::TestAppContext) {
        // As in Euro-Office: typing a term selects the first hit, the panel does not dim the
        // ribbon, and a ribbon command takes the keyboard from the search box
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("abc cat dog cat"));
            this.run_cmd("replace", cx);
            assert!(this.find_open && !this.dialog_open(), "the search panel dims the ribbon");
            // Replace puts the caret in the replace box; the term is typed in the search box
            this.find_field = 0;
            this.find_ed = Editor::new("cat");
            this.on_edited();
            assert_eq!(this.ed.selection(), 4..7, "the first hit is not selected while typing");
            this.run_from_ribbon("bold", cx);
            assert!(this.find_open && !this.find_focus, "a ribbon command keeps the keyboard in the search box");
            assert!(this.doc.char_format_at(this.ed.selection()).bold, "bold did not reach the hit");
        });
    }

    #[gpui::test]
    fn cancel_on_the_comment_card_discards_what_was_typed(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("abc cat"));
            this.run_cmd("co-addcomment", cx);
            assert!(this.cmt_edit);
            this.cmt_ed = Editor::new("note");
            this.on_edited();
            assert_eq!(this.doc.paragraphs().next().unwrap().comments.len(), 1, "the comment is not on the paragraph");
            this.cmt_cancel();
            assert!(!this.cmt_edit);
            assert!(this.doc.paragraphs().next().unwrap().comments.is_empty(), "Cancel kept the comment");
        });
    }

    #[gpui::test]
    fn the_list_closes_on_another_button_and_the_action_still_runs(cx: &mut gpui::TestAppContext) {
        // 一覧(▾)の閉じ方の約束: 他のボタンを押すと畳まれ、押した操作は
        // そのまま効く
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            // 一覧は docx のときに開く(adoc ではスタイルの面へ案内する)
            this.native = false;
            this.set_doc(Document::plain("本文の字。"));
            this.ed.select_all();
            this.run_cmd("fontsize", cx);
            assert_eq!(this.open_list, Some("fontsize"), "fontsize の一覧が開いていない(前提が崩れた)");
            this.run_from_ribbon("bold", cx);
            assert!(this.open_list.is_none(), "他のボタンを押しても一覧が畳まれない");
            assert!(
                this.doc.char_format_at(this.ed.selection()).bold,
                "畳んだだけで太字が効いていない — 押した操作はそのまま効く約束"
            );
        });
    }

    #[gpui::test]
    fn the_ribbon_is_inert_while_a_dialog_is_open(cx: &mut gpui::TestAppContext) {
        // 小窓(…)が開いている間はリボン全体が無効。閉じる道(Esc・
        // 小窓の中のボタン)は run_cmd 直呼びなので今のまま
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("本文の字。"));
            this.ed.select_all();
            this.run_cmd("watermark", cx);
            assert!(this.dialog_open(), "透かしで小窓が開いていない(前提が崩れた)");
            this.run_from_ribbon("bold", cx);
            assert!(
                !this.doc.char_format_at(this.ed.selection()).bold,
                "小窓中にリボンの bold が通った — リボンは無効の約束"
            );
            assert!(this.wm_edit, "弾いただけのつもりが小窓まで消えた");
        });
    }

    #[gpui::test]
    fn opening_and_saving_py_keeps_plain_text(cx: &mut gpui::TestAppContext) {
        // 発注者 2026-08-14「pyedit は使うな、writer を使え」。
        // **docx に化けさせない** — 化けたら plugins から読めなくなる
        let dir = std::env::temp_dir().join(format!("ow-py-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("見本.py");
        let src = "def 税込(x):\n    return round(float(x) * 1.1)\n";
        std::fs::write(&f, src).unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(f.clone());
            // 字下げが保たれていること(Python は字下げが構文)
            assert!(this.doc.body_text().contains("    return"), "字下げが消えた");
            assert!(this.status.contains("文字だけ"), "{}", this.status);
            // そのまま保存 → 中身が変わらない
            this.save_to(f.clone());
            let back = std::fs::read_to_string(&f).unwrap();
            assert_eq!(back, src, "往復で中身が変わった");
            // zip(docx)になっていないこと
            assert!(!back.starts_with("PK"), "docx に化けている");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recognises_plain_text_extensions() {
        use crate::doc::is_plain_ext;
        for e in ["py", "PY", "txt", "toml", "json", "csv"] {
            assert!(is_plain_ext(e), "{e} は素の文字のはず");
        }
        // Markdown is a document, not plain text
        for e in ["docx", "html", "xlsx", "png", "md", "MD"] {
            assert!(!is_plain_ext(e), "{e} は素の文字ではない");
        }
        assert!(crate::doc::is_md_ext("md") && crate::doc::is_md_ext("MD") && !crate::doc::is_md_ext("txt"));
    }

    /// A `.md` file opens as a document (headings, rule, nested lists, table, Japanese text) and
    /// Ctrl+S writes Markdown again, with the same meaning
    #[gpui::test]
    fn opening_and_saving_md_keeps_markdown(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-md-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("報告.md");
        let src = "# 報告\n\n## 概要\n\n本文です。\n\n---\n\n1. 一つ目\n   - 入れ子\n2. 二つ目\n\n| 項目 | 金額 |\n| --- | ---: |\n| 机 | 12,000 |\n";
        std::fs::write(&f, src).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(f.clone());
            let styles: Vec<_> = this.doc.paragraphs().map(|p| p.style).collect();
            assert_eq!(styles[0], typeset::ParaStyle::Heading(1));
            assert_eq!(styles[1], typeset::ParaStyle::Heading(2));
            assert_eq!(this.doc.tables().count(), 1, "the table is a table");
            assert!(this.doc.paragraphs().any(|p| p.list == typeset::ListKind::Number));
            assert!(!this.status.contains("文字だけ"), "{}", this.status);
            this.save_to(f.clone());
            let back = std::fs::read_to_string(&f).unwrap();
            assert_eq!(back, src, "the Markdown changed on a plain save");
            assert!(!this.dirty);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A docx saved as `.md` says what Markdown could not hold, in the notes and the status line
    #[gpui::test]
    fn a_docx_saved_as_md_lists_what_is_lost(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-md2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let docx = dir.join("p.docx");
        std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"), &docx).unwrap();
        let md = dir.join("p.md");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(docx.clone());
            this.notes.clear();
            this.save_to(md.clone());
            let text = std::fs::read_to_string(&md).unwrap();
            assert!(!text.is_empty() && !text.starts_with("PK"), "Markdown text was not written");
            assert!(!this.notes.is_empty(), "nothing is listed, but a docx has a look Markdown cannot hold");
            assert!(this.status.contains(ui::t!("md_not_written_listed")), "{}", this.status);
            assert_eq!(this.path.as_deref(), Some(md.as_path()), "Save As moves the file to the new one");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **表の行と列を足す・消すが模型に届く。**
    ///
    /// 2026-08-15 まで writer には「3×3 を末尾に置く」しか無く、
    /// **行の足し方が無かった** — 帳票は必ず行が増えるので、右パネルに
    /// 出すと同時にここで見張る
    #[gpui::test]
    fn table_rows_and_columns_can_be_added_and_removed(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.run_cmd("instable-go", cx);
            let (r0, c0) = {
                let t = this.doc.tables().next().expect("表がある");
                (t.rows.len(), t.rows[0].len())
            };
            assert_eq!((r0, c0), (3, 3), "3×3 で始まる");
            // カーソルを表の中へ(右パネルはここでだけ表の面を出す)
            this.switch_target(Target::Cell { table: 0, row: 1, col: 1 });
            assert!(this.cursor_table().is_some(), "表の中と分からない");
            let body = this.doc.body_text();

            this.table_add_row(true);
            assert_eq!(this.doc.tables().next().unwrap().rows.len(), 4, "行が増えない");
            this.table_add_col(false);
            assert_eq!(this.doc.tables().next().unwrap().rows[0].len(), 4, "列が増えない");
            this.table_del_row();
            assert_eq!(this.doc.tables().next().unwrap().rows.len(), 3, "行が減らない");
            this.table_del_col();
            assert_eq!(this.doc.tables().next().unwrap().rows[0].len(), 3, "列が減らない");
            // **本文を巻き添えにしない。** 消したあとに編集先を移すとき、
            // 手元に残ったセルの字を書き戻すと本文の1段落目が潰れる
            // (2026-08-15 実機で踏んだ)。段落の数と字が変わらないこと
            assert_eq!(
                this.doc.body_text(),
                body,
                "行や列を消したら本文が書き換わった(セルの字が本文へ流れた)"
            );
        });
    }

    /// **カーソルは字を描いた高さに立つ。**
    ///
    /// 字より高い行(見出しの 1.25 行や、固定の行の高さ)は、字を
    /// `dip_mm` だけ下げて描きます。カーソルは下げる前の `y_mm` に立って
    /// いたので、字より上にずれていました(型紙 e22e6b47 の見出しで
    /// 2.28mm。2026-09-23 発注者)。
    #[gpui::test]
    fn the_caret_stands_on_the_baseline_the_letters_are_drawn_on(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = typeset::Document::plain("Heading");
            if let Some(typeset::Block::Para(p)) = d.blocks.first_mut() {
                // 40pt の固定の行。字(10.5pt)は箱の上から 0.8 の所まで下がる
                p.line_pt = Some((40.0, true));
            }
            this.doc = d;
            this.relayout();
            this.ed.move_to(3, false);
            let line = this
                .page
                .lines
                .iter()
                .find(|l| l.from_body && !l.cells.is_empty())
                .expect("本文の行が無い")
                .clone();
            assert!(line.dip_mm > 0.5, "字が下がっていない(試験の前提が崩れた): {}", line.dip_mm);
            let (_, cy_mm, _) = this.caret_xy();
            assert!(
                (cy_mm - (line.y_mm + line.dip_mm)).abs() < 0.01,
                "カーソルが {cy_mm} に立ち、字は {} に描かれている",
                line.y_mm + line.dip_mm
            );
        });
    }

    /// The IME's candidate window goes under the caret: its rectangle is one
    /// pixel wide, starts at the caret's left edge in the window and moves with
    /// the caret and the scroll.
    #[gpui::test]
    fn the_candidate_window_rectangle_follows_the_caret(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.doc = typeset::Document::plain("abcdef");
            this.relayout();
            let pane = gpui::Bounds::new(gpui::point(px(10.0), px(300.0)), size(px(500.0), px(200.0)));
            this.ed.move_to(0, false);
            let first = this.ime_rect(pane);
            this.ed.move_to(3, false);
            let moved = this.ime_rect(pane);
            assert_eq!(f32::from(moved.size.width), 1.0);
            assert!(f32::from(moved.origin.x) > f32::from(first.origin.x), "the rectangle did not follow the caret");
            assert_eq!(moved.origin.y, first.origin.y);
            let (x, _, _) = this.caret_xy();
            let want = 10.0 + 28.0 + x * PX_PER_MM * this.zoom;
            assert!((f32::from(moved.origin.x) - want).abs() < 0.01, "{} against {want}", f32::from(moved.origin.x));
        });
    }

    /// **表のセルの中でもカーソルが立つ**(2026-09-21 発注者「カーソルが
    /// 表の中では消えてしまう」)。セルの行が引けないと、カーソルは本文の
    /// 左端へ逃げます。セルの箱の中に立つことを見ます
    #[gpui::test]
    fn the_caret_stands_inside_a_table_cell(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.run_cmd("instable-go", cx);
            for (row, col) in [(0usize, 0usize), (1, 1), (2, 2)] {
                this.switch_target(Target::Cell { table: 0, row, col });
                this.relayout();
                let (cx_mm, cy_mm, pt) = this.caret_xy();
                let box_h = this
                    .page
                    .cell_boxes
                    .iter()
                    .find(|b| (b.table, b.row, b.col) == (0, row, col))
                    .unwrap_or_else(|| panic!("セル {row},{col} の箱がありません"));
                assert!(pt > 0.0, "カーソルの大きさが 0: 行{row} 列{col}");
                assert!(
                    cx_mm >= box_h.x_mm - 0.5 && cx_mm <= box_h.x_mm + box_h.w_mm + 0.5,
                    "カーソルの x がセルの外: {cx_mm} はセル {row},{col} の {}..{} の外",
                    box_h.x_mm,
                    box_h.x_mm + box_h.w_mm
                );
                assert!(
                    cy_mm >= box_h.top_mm - 0.5 && cy_mm <= box_h.top_mm + box_h.h_mm + 0.5,
                    "カーソルの y がセルの外: {cy_mm} はセル {row},{col} の {}..{} の外",
                    box_h.top_mm,
                    box_h.top_mm + box_h.h_mm
                );
            }
        });
    }

    /// The table goes with its last row and with its last column, as in Euro-Office, and one Undo
    /// brings it back
    #[gpui::test]
    fn a_table_goes_with_its_last_row_or_column(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.run_cmd("instable-go", cx);
            let (rows, cols) = this.doc.tables().next().map(|t| (t.rows.len(), t.rows[0].len())).unwrap();
            for (n, col) in [(rows, false), (cols, true)] {
                this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
                for left in (0..n).rev() {
                    this.acted = false;
                    if col { this.table_del_col() } else { this.table_del_row() }
                    let now = this.doc.tables().next().map_or(0, |t| if col { t.rows[0].len() } else { t.rows.len() });
                    assert_eq!(now, left);
                }
                for _ in 0..n {
                    this.undo_step();
                }
                let t = this.doc.tables().next().unwrap();
                assert_eq!((t.rows.len(), t.rows[0].len()), (rows, cols));
            }
        });
    }

    /// **ネイティブ文書は意味だけを往復する**(2026-08-16。段階C の門番)。
    /// 開く → 打つ → 保存 → 開き直す、で意味が同じこと
    #[gpui::test]
    fn opening_and_saving_adoc_round_trips_the_semantics(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-adoc-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本.adoc");
        let src = "= 月次報告\n\n== まとめ\n\n**要点**だけ書く。\n";
        std::fs::write(&path, src).unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            assert!(this.native, "ネイティブとして開いていない: {}", this.status);
            assert_eq!(this.doc.props.title, "月次報告");
            let ps: Vec<_> = this.doc.paragraphs().collect();
            // **表題も本文の段落**(2026-08-18)。見出しはその次
            assert_eq!(ps[0].style, typeset::ParaStyle::Title);
            assert_eq!(ps[1].style, typeset::ParaStyle::Heading(1));
            // **意味だけ** — 見た目は本文に入らない(見出しの 16pt は
            // テンプレートの側で、合成のときに乗る)
            assert_eq!(ps[1].runs[0].size_pt, None, "本文に見た目が焼き付いた");

            this.save_to(path.clone());
            let back = std::fs::read_to_string(&path).unwrap();
            assert_eq!(back, src, "保存で意味が崩れた");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **手描きの線は adoc の保存で SVG の絵になる**(2026-08-18)。
    /// 前は黙って消えていた。独自の書き方を足さず `image::` で置く
    #[gpui::test]
    fn pen_strokes_become_svg_when_saved_as_adoc(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-ink-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("筆の見本.adoc");

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("本文です。"));
            this.native = true;
            this.run_cmd("pen", cx);
            this.ink_begin(10.0, 10.0);
            this.ink_move(20.0, 18.0);
            this.ink_move(30.0, 12.0);
            this.ink_end();
            assert!(!this.doc.ink.is_empty(), "筆が残らない");

            this.save_to(path.clone());
            assert!(this.doc.ink.is_empty(), "保存しても筆が模型に残っている");

            let svg = dir.join("images/筆1.svg");
            assert!(svg.is_file(), "SVG が作られない: {}", this.status);
            let content = std::fs::read_to_string(&svg).unwrap();
            assert!(content.starts_with("<svg "), "SVG の形でない: {content}");
            assert!(content.contains("stroke=\"#1C3B52\""), "ペンの色が入らない: {content}");

            // 本文は image:: で指す(独自の書き方を足していない)
            let adoc = std::fs::read_to_string(&path).unwrap();
            assert!(adoc.contains("image::images/筆1.svg[]"), "image:: が無い: {adoc}");
            // **Do not change it silently.** Say so in the status bar.
            assert!(this.status.contains("SVG"), "状態行が言っていない: {}", this.status);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **見出し4・5 をボタンから掛けられる**(2026-08-18)。
    /// 掛けた段落は adoc で `=====` `======` になる
    #[gpui::test]
    fn headings_four_and_five_apply_and_save(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-h45-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本.adoc");
        std::fs::write(&path, "= 題\n\n一つ目です。\n\n二つ目です。\n").unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            // 「一つ目です。」の中にカーソルを置いて見出し4に
            let at = this.doc.body_text().find("一つ目").expect("本文が無い");
            this.ed.move_to(at + 3, false);
            this.set_para_style(4);
            this.save_to(path.clone());
            let back = std::fs::read_to_string(&path).unwrap();
            assert!(back.contains("===== 一つ目です。"), "見出し4 にならない:\n{back}");
            assert!(back.contains("二つ目です。"), "他の段落が変わった:\n{back}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 筆を絵にしても、**本文の字は1文字も変わらない**
    #[gpui::test]
    fn turning_strokes_into_a_picture_leaves_the_text(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-ink2-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本.adoc");
        let src = "= 題\n\n一つ目の段落です。\n\n二つ目の段落です。\n\n三つ目の段落です。\n";
        std::fs::write(&path, src).unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.open(path.clone());
            this.run_cmd("pen", cx);
            this.ink_begin(30.0, 120.0);
            this.ink_move(60.0, 130.0);
            this.ink_end();
            this.save_to(path.clone());
            let back = std::fs::read_to_string(&path).unwrap();
            let text = |s: &str| s.replace("\n", "").replace(" ", "");
            let no_icon: String = back
                .lines()
                .filter(|l| !l.starts_with("image::"))
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(text(&no_icon), text(src), "本文が変わった:\n{back}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **adoc から docx を書き出すと、テンプレートがスタイル定義になる**
    /// (2026-08-18)。本文の側には見た目を焼き付けない。
    /// 書き出しなので、原稿の保存先は adoc のままにする —
    /// docx に移ると、次の Ctrl+S が原稿ではなく docx を上書きする
    #[gpui::test]
    fn docx_export_goes_through_the_template(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-dtmpl-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let adoc = dir.join("見本.adoc");
        std::fs::write(&adoc, "= 題\n\n== 節\n\n本文です。\n").unwrap();
        let docx = dir.join("見本.docx");

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(adoc.clone());
            assert!(this.native, "ネイティブとして開いていない");
            this.save_to(docx.clone());

            // 原稿の保存先は動かない
            assert_eq!(this.path.as_deref(), Some(adoc.as_path()),
                       "書き出しで保存先が docx に移った: {}", this.status);

            let bytes = std::fs::read(&docx).unwrap();
            let parts = |name: &str| {
                let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
                let mut f = z.by_name(name).unwrap();
                let mut s = String::new();
                std::io::Read::read_to_string(&mut f, &mut s).unwrap();
                s
            };
            // 既定のテンプレートの見出し1 は 16pt の太字
            let styles = parts("word/styles.xml");
            assert!(styles.contains(r#"w:styleId="Heading1""#), "見出しの定義が無い");
            assert!(styles.contains(r#"<w:sz w:val="32"/>"#), "16pt が定義に入らない");
            // 本文は名乗るだけ
            let body = parts("word/document.xml");
            assert!(body.contains(r#"w:val="Heading1""#), "pStyle が無い");
            assert!(!body.contains(r#"<w:sz w:val="32"/>"#), "本文に大きさが焼き付いた");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 開いた直後に「変更あり」の印が付かない(付くと、触っていないのに
    /// 保存を促されて、上書きの事故に繋がる)
    #[gpui::test]
    fn a_freshly_opened_file_is_not_marked_changed(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-adoc3-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本3.adoc");
        std::fs::write(&path, "== 見出し\n\n本文。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            assert!(!this.dirty, "開いた直後に変更ありになった");
            this.relayout();
            assert!(!this.dirty, "組み直しただけで変更ありになった");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The `書式` folder of a test folder (made when missing)
    fn fdir(dir: &std::path::Path) -> std::path::PathBuf {
        let d = dir.join("書式");
        let _ = std::fs::create_dir_all(&d);
        d
    }

    /// **ネイティブでは見た目を直に変えさせない**(2026-08-16。C-2 の門番)。
    /// 押すと右のスタイルの面が開き、「新しく作る」で名前を決めると
    /// **テンプレートに入ります**(2026-09-02 の決め「書く処理を実装する」で、
    /// 2026-08-18 の「書き替えない」の試験を置き替えました)。
    #[gpui::test]
    fn in_the_native_app_a_look_becomes_a_style_in_the_template(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-c2-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本.adoc");
        std::fs::write(&path, ":書式: 見本の型\n\n本文の字。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.open(path.clone());
            assert!(this.native);

            // 字を大きく → 直には掛からず、右のスタイルの面が開く
            this.run_cmd("incfont", cx);
            assert!(this.rp_open && this.rp_tab == 2, "スタイルの面が開かない: {}", this.status);
            let ps: Vec<_> = this.doc.paragraphs().collect();
            assert_eq!(ps[0].runs[0].size_pt, None, "直接書式が本文に入った");

            // 「新しく作る」→ 名前を決める → テンプレートに節ができる。
            // 名指しの「見本の型」は隣に無いので、写しが隣にできる
            this.style_new_start();
            assert!(this.style_new.is_some(), "名前の欄が開かない");
            this.style_new = Some(typeset::theme::StyleDef {
                size_pt: Some(16.0),
                ..this.style_new.take().unwrap()
            });
            this.style_ed = typeset::Editor::new("大見出し");
            this.style_commit();
            assert!(this.style_new.is_none());
            let at = dir.join("書式").join("見本の型.toml");
            assert!(at.exists(), "テンプレートが隣に書かれていない: {}", this.status);
            assert_eq!(
                this.tmpl.style("大見出し").and_then(|d| d.size_pt),
                Some(16.0),
                "書いた定義が画面に効いていない: {}",
                this.status
            );
            assert_eq!(this.tmpl_path.as_deref(), Some(at.as_path()), "書いた物を着ていない");
            let s = this.status.to_string();
            assert!(s.contains("書きました"), "書いたことを言っていない: {s}");
            assert!(s.contains("写し"), "写しを作ったことを言っていない: {s}");
            let file = std::fs::read_to_string(&at).unwrap();
            assert!(file.contains("[スタイル.大見出し]"), "節が無い:\n{file}");
            assert!(file.contains("大きさ = 16"), "大きさが無い:\n{file}");
            let ps: Vec<_> = this.doc.paragraphs().collect();
            assert_eq!(ps[0].style_id.as_deref(), Some("大見出し"));
            assert_eq!(ps[0].runs[0].size_pt, None, "決めた後も本文は意味だけ");

            // 保存しても本文は意味だけ(**スタイルの名前は載る**)
            this.save_to(path.clone());
            let back = std::fs::read_to_string(&path).unwrap();
            assert!(!back.contains("pt"), "見た目が本文に漏れた: {back}");
            assert!(back.contains("[.大見出し]"), "段落のスタイル名が保存で消えた: {back}");

            // **既にある名前なら、定義はそのままで着るだけ**
            this.style_new_start();
            this.style_ed = typeset::Editor::new("大見出し");
            this.style_commit();
            assert_eq!(this.tmpl.style("大見出し").and_then(|d| d.size_pt), Some(16.0),
                       "既にある定義を書き替えた");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **押したときだけ変わる**(2026-08-16。段階D の門番)。押すまで docx は
    /// docx のまま。押すとネイティブになり、見た目はテンプレートへ移る
    #[gpui::test]
    fn adoc_format_separates_text_from_formatting(cx: &mut gpui::TestAppContext) {
        // **直接書式を持つ見本を選ぶ。** よく出来た docx はスタイル任せで
        // 直接書式を持たない(報告書.docx がそうだった)— この操作の効き目を
        // 見るには、泥のある物で測る
        let src = ["../sample/カタログ.docx", "../sample/議事録.docx", "../sample/送付状.docx"]
            .iter()
            .map(std::path::Path::new)
            .find(|p| p.exists());
        let Some(src) = src else {
            eprintln!("見本の docx が無いので飛ばす");
            return;
        };
        // Work on a copy: converting writes the .adoc and its format beside the docx, and
        // must not write into sample/
        let dir = std::env::temp_dir().join(format!("writer-separate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join(src.file_name().unwrap());
        std::fs::copy(src, &copy).unwrap();
        let src = copy;
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(src.to_path_buf());
            assert!(!this.native, "開いただけで変わった(押したときだけのはず)");
            let before = this
                .doc
                .paragraphs()
                .flat_map(|p| p.runs.iter())
                .filter(|r| r.size_pt.is_some() || r.font.is_some())
                .count();

            this.distill_now();
            assert!(this.native, "adoc 形式にならない");
            let after = this
                .doc
                .paragraphs()
                .flat_map(|p| p.runs.iter())
                .filter(|r| r.size_pt.is_some() || r.font.is_some())
                .count();
            assert_eq!(after, 0, "本文に見た目が残った({before} → {after})");
            let _ = before;
            assert!(this.doc.template.is_some(), "テンプレートの名前が付かない");
            // 見た目はテンプレートの側にある
            assert!(
                this.tmpl.size_pt.is_some() || !this.tmpl.styles.is_empty(),
                "テンプレートが空(見た目がどこにも行っていない)"
            );
            // 二度押しは断る
            this.distill_now();
            assert!(this.status.contains("もう adoc"), "二度目を断らない: {}", this.status);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **字を大きくすると、隣のテンプレートに書かれる。** 直るのは
    /// テンプレートなので、同じスタイルの所が一度に変わります
    /// (2026-09-02 の決め「書く処理を実装する」で、2026-08-18 の
    /// 「言うだけ」の試験を置き替えました)。
    #[gpui::test]
    fn larger_text_writes_the_size_into_the_template(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-c3-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let at = fdir(&dir).join("標準.toml");
        std::fs::write(&at, "# 手で書いた注釈\n[スタイル.見出し1]\n大きさ = 16\n").unwrap();
        let path = dir.join("見本.adoc");
        std::fs::write(&path, "== ひとつめ\n\n本文。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            assert_eq!(this.tmpl.style("見出し1").and_then(|d| d.size_pt), Some(16.0));
            this.ed.move_to(0, false);
            this.tweak_style(1);
            assert_eq!(this.tmpl.style("見出し1").and_then(|d| d.size_pt), Some(17.0),
                       "画面のテンプレートが変わっていない: {}", this.status);
            let s = this.status.to_string();
            assert!(s.contains("見出し1"), "どのスタイルかを言っていない: {s}");
            assert!(s.contains("標準.toml"), "書いたファイルを言っていない: {s}");
            assert!(!s.contains("写し"), "隣の物をその場で直したのに写しと言った: {s}");
            // 合成にも効く
            let c = typeset::theme::compose(&this.doc, &this.tmpl);
            let cps: Vec<_> = c.paragraphs().collect();
            assert_eq!(cps[0].runs[0].size_pt, Some(17.0), "合成に効いていない");
            // 太字と揃えも同じ道
            this.toggle_style_flag("bold");
            this.set_style_align(typeset::Align::Center);
            let d = this.tmpl.style("見出し1").unwrap();
            assert!(d.bold);
            assert_eq!(d.align, Some(typeset::Align::Center));
        });
        // **その行だけが変わり、注釈は残る**
        let file = std::fs::read_to_string(&at).unwrap();
        assert!(file.contains("# 手で書いた注釈"), "注釈が消えた:\n{file}");
        assert!(file.contains("大きさ = 17"), "大きさが書かれていない:\n{file}");
        assert!(file.contains("太字 = true"), "太字が書かれていない:\n{file}");
        assert!(file.contains("揃え = \"中央\""), "揃えが書かれていない:\n{file}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 着替えは役割と名前を使い分ける — 役割で出る名前は二重に名乗らない
    #[gpui::test]
    fn restyling_tells_role_and_name_apart(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-c3b-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本.adoc");
        std::fs::write(&path, "本文。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            this.wear_style("見出し2");
            let p = this.doc.paragraphs().next().unwrap();
            assert_eq!(p.style, typeset::ParaStyle::Heading(2));
            assert_eq!(p.style_id, None, "役割で出る名前を二重に名乗った");

            this.wear_style("注意書き");
            let p = this.doc.paragraphs().next().unwrap();
            assert_eq!(p.style_id.as_deref(), Some("注意書き"));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **選んでいれば字に、選んでいなければ段落に**(2026-08-16。文字単位の
    /// スタイルの門番)。語を1つ選んで直したのに段落ぜんぶが変わる、では
    /// 直接書式の手軽さに勝てない
    /// **見た目のボタンはスタイルの一覧へ案内する**(2026-08-17)。
    ///
    /// 前は押すたびに「名前を付けてください」と聞いていたので、同じ見た目を
    /// 使い回せず、外す方法もありませんでした。
    #[gpui::test]
    fn in_the_native_app_the_look_button_opens_the_style_list(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-toggle-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本.adoc");
        std::fs::write(&path, ":template: 見本の型\n\nここは大事なところ。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.open(path.clone());
            this.ed.move_to(9, false);
            this.ed.move_to(15, true);

            this.run_cmd("fontcolor", cx);
            assert!(this.rp_open, "右のパネルが開かない");
            assert_eq!(this.rp_tab, 2, "スタイルの面が出ていない");
            assert!(this.style_new.is_none(), "いきなり新設の画面が出た: {}", this.status);

            // 一覧から着る → 外す、が通ること
            this.tmpl.styles.push(typeset::theme::StyleDef {
                name: "注意".into(),
                color: Some("C00000".into()),
                ..Default::default()
            });
            this.ed.move_to(9, false);
            this.ed.move_to(15, true);
            this.wear_style("注意");
            let attached = |this: &Writer| {
                this.doc.paragraphs().next().unwrap().runs.iter()
                    .filter(|r| r.fmt.style_id.as_deref() == Some("注意")).count()
            };
            assert!(attached(this) > 0 || this.doc.paragraphs().next().unwrap().style_id.is_some(),
                    "着られていない");

            this.ed.move_to(9, false);
            this.ed.move_to(15, true);
            this.strip_style();
            assert_eq!(attached(this), 0, "外れていない: {}", this.status);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn the_style_applies_only_to_the_selection(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-char-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本.adoc");
        std::fs::write(&path, ":template: 見本の型\n\nここは大事なところ。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.open(path.clone());
            // 「大事」だけを選ぶ(バイト位置。「ここは」は 9 バイト)
            this.ed.move_to(9, false);
            this.ed.move_to(15, true);
            this.run_cmd("fontcolor", cx);
            assert!(this.rp_open && this.rp_tab == 2, "スタイルの面が開かない: {}", this.status);
            // その面から新しく作る
            this.style_new = Some(typeset::theme::StyleDef {
                color: Some("C00000".into()),
                ..Default::default()
            });
            this.style_ed = typeset::Editor::new("注意");
            this.style_commit();

            let p = this.doc.paragraphs().next().unwrap();
            assert_eq!(p.style_id, None, "段落に名前が付いた(選んだのは字だけ)");
            let attached: Vec<&str> = p
                .runs
                .iter()
                .filter(|r| r.fmt.style_id.as_deref() == Some("注意"))
                .map(|r| r.text.as_str())
                .collect();
            assert_eq!(attached, vec!["大事"], "選んだ字だけに付いていない");

            // 保存すると [.注意]#大事# で残る(字の前後が語の切れ目でないときは
            // Asciidoctor と同じく ## で囲む。2026-09-02 のエンジンの書き換え)
            this.save_to(path.clone());
            let back = std::fs::read_to_string(&path).unwrap();
            assert!(back.contains("[.注意]#大事#") || back.contains("[.注意]##大事##"),
                    "文字スタイルが保存されない: {back}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **組み方の2値**(2026-08-17)。Web のテンプレート(横幅可変・区切り
    /// なし)を着せると、紙の幅で折らず1本の流れになる
    #[gpui::test]
    fn the_layout_mode_switches_to_web_reflow(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 何ページにもなる長さの本文
        let mut body = String::from("= 題\n:template: web\n\n");
        for i in 0..120 {
            body.push_str(&format!("これは {i} 段落目の本文です。ながながと書きます。\n\n"));
        }
        std::fs::write(dir.join("長い.adoc"), &body).unwrap();
        std::fs::write(dir.join("web.toml"), "[組み方]\n横幅 = \"可変\"\n区切り = \"なし\"\n")
            .unwrap();
        // 比べる相手(紙のまま)
        std::fs::write(dir.join("紙.adoc"), body.replace(":template: web", ":template: 紙"))
            .unwrap();
        std::fs::write(dir.join("紙.toml"), "[スタイル.本文]\n").unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("紙.adoc"));
            assert!(this.tmpl.setting == Default::default(), "紙のはず");
            let paper = this.total_pages();
            assert!(paper > 1, "紙で1ページに収まった(前提が崩れた): {paper}");

            this.open(dir.join("長い.adoc"));
            assert!(this.tmpl.setting.endless(), "組み方が読めていない: {}", this.status);
            assert_eq!(this.total_pages(), 1, "区切りなしなのに折れた");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **発表の組み方**(2026-08-17)。1節=1枚で、段落が枚を跨がない
    #[gpui::test]
    fn presentation_layout_gives_one_slide_per_section(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-slide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 3つの節。どれも1枚に収まる短さ
        let body = "= 題\n:template: 発表\n\n\
                    == ひとつめ\n\n短い本文。\n\n\
                    == ふたつめ\n\n短い本文。\n\n\
                    == みっつめ\n\n短い本文。\n";
        std::fs::write(dir.join("話.adoc"), body).unwrap();
        std::fs::write(dir.join("発表.toml"), "[組み方]\n区切り = \"節\"\n跨ぎ = false\n")
            .unwrap();
        // 比べる相手(紙)。同じ中身なら1枚に収まる
        std::fs::write(dir.join("紙.adoc"), body.replace(":template: 発表", ":template: 紙"))
            .unwrap();
        std::fs::write(dir.join("紙.toml"), "[スタイル.本文]\n").unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("紙.adoc"));
            assert_eq!(this.total_pages(), 1, "紙では1枚に収まる(前提)");

            this.open(dir.join("話.adoc"));
            assert!(this.tmpl.setting.per_section(), "組み方が読めていない: {}", this.status);
            assert!(this.tmpl.setting.keep, "跨がないが読めていない");
            // **1枚目は表題**(2026-08-18 に表題が本文の段落になった)。
            // 発表なら題の枚があるのが普通の形です。節は3つなので合わせて4枚
            assert_eq!(this.total_pages(), 4, "表題の枚 + 節ごとに1枚になっていない");

            // **見出しと本文が同じ枚に載る。** 枚数だけ合っていても、
            // 見出しだけの枚と本文だけの枚に割れていたら発表にならない
            // (2026-08-17、実機で1枚目が見出しだけに見えたので数え直した)
            let mut sheet = vec![String::new(); this.total_pages()];
            for line in &this.page.lines {
                if !line.from_body {
                    continue;
                }
                let (p, _) = this.page_of_roll(line.y_mm);
                sheet[p].extend(line.cells.iter().map(|c| c.ch));
            }
            assert!(sheet[0].contains("題"), "1枚目が表題でない: {sheet:?}");
            for (i, section) in ["ひとつめ", "ふたつめ", "みっつめ"].iter().enumerate() {
                assert!(sheet[i + 1].contains(section), "{}枚目に見出し「{section}」が無い: {sheet:?}", i + 2);
                assert!(sheet[i + 1].contains("短い本文。"), "{}枚目に本文が無い: {sheet:?}", i + 2);
            }
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **新しい文書は adoc 形式で始まる**(2026-08-17 発注者「もう、adoc から
    /// はじめましょう」)。docx は本文と書式が混ざるので、後から機械で構造を
    /// 拾い直すことになります。
    #[gpui::test]
    fn a_new_document_is_in_adoc_format(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            assert!(this.native, "新規が docx になっている");
            // 書式は本文に入らず、テンプレートの側にある
            assert!(!this.tmpl.styles.is_empty(), "テンプレートが空");
            for p in this.doc.paragraphs() {
                for r in &p.runs {
                    assert_eq!(r.size_pt, None, "本文に大きさが焼き付いている");
                }
            }
            // A look-only button goes to the Styles list (2026-09-11: underline
            // and strikethrough apply directly, like bold and italic).
            this.run_cmd("fontcolor", cx);
            assert!(this.rp_open && this.rp_tab == 2, "スタイルの面が開かない");
        });
    }

    /// The Word document tile of the home page: an untitled document in the compatible mode,
    /// whose Save proposes a .docx
    #[gpui::test]
    fn a_new_word_document_is_a_docx_document(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            assert!(this.native && !this.is_new_docx(), "a new document is adoc");
            this.make_docx();
            assert!(!this.native && this.is_new_docx());
            assert!(this.path.is_none() && !this.dirty);
        });
    }

    /// 互換(docx)では今までどおり直に掛かる — 封じるのはネイティブだけ
    #[gpui::test]
    fn direct_formatting_still_works_in_a_compatibility_document(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            // 新規は adoc 形式なので、docx を開いた状態を作る
            this.native = false;
            this.rp_open = false;
            this.run_cmd("incfont", cx);
            assert!(this.style_new.is_none(), "docx で誘導が出た");
            assert!(!this.rp_open, "docx でスタイルの面が開いた");
        });
    }

    /// **フォルダに書式のファイルを1つ置けば、そのフォルダの文書が使う。**
    ///
    /// 発注者 2026-08-18「原則は、ディレクトリーの書式用のファイルをひとつ
    /// おく。それがテンプレート」。本文に `:template:` と書かなくても効きます。
    #[gpui::test]
    fn uses_the_folders_template_file(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-folder-tmpl-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(
            fdir(&dir).join("標準.toml"),
            "[スタイル.見出し1]\n大きさ = 30\n",
        )
        .unwrap();
        let doc = dir.join("案内.adoc");
        std::fs::write(&doc, "== 見出し\n\n本文。\n").unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(doc.clone());
            // 名指しは無いのに、フォルダの書式が効いている
            assert_eq!(this.doc.template, None, "本文が名前を持ってしまった");
            let c = typeset::theme::compose(&this.doc, &this.tmpl);
            let ps: Vec<_> = c.paragraphs().collect();
            assert_eq!(ps[0].runs[0].size_pt, Some(30.0), "フォルダの書式が効いていない");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn h1_size(this: &Writer) -> Option<f32> {
        let c = typeset::theme::compose(&this.doc, &this.tmpl);
        let ps: Vec<_> = c.paragraphs().collect();
        ps[0].runs[0].size_pt
    }

    /// **Two formats in one folder are used by two documents** (DESIGN, "テンプレートと書式を
    /// 分ける", 2026-12-14). The folder holds a notice and a report; each document names its own.
    #[gpui::test]
    fn two_formats_in_one_folder_serve_two_documents(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-two-formats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::write(fdir(&dir).join("通知文.toml"), "[スタイル.見出し1]\n大きさ = 21\n").unwrap();
        std::fs::write(fdir(&dir).join("報告書.toml"), "[スタイル.見出し1]\n大きさ = 33\n").unwrap();
        std::fs::write(dir.join("通知.adoc"), ":書式: 通知文\n\n== 見出し\n\n本文。\n").unwrap();
        std::fs::write(dir.join("報告.adoc"), ":書式: 報告書\n\n== 見出し\n\n本文。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("通知.adoc"));
            assert_eq!(h1_size(this), Some(21.0));
            this.open(dir.join("報告.adoc"));
            assert_eq!(h1_size(this), Some(33.0));
            // Editing the look of one document changes that format only
            this.ed.move_to(0, false);
            this.tweak_style(1);
            assert_eq!(h1_size(this), Some(34.0), "{}", this.status);
        });
        let notice = std::fs::read_to_string(fdir(&dir).join("通知文.toml")).unwrap();
        assert!(notice.contains("大きさ = 21"), "the other format changed:\n{notice}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A format of the same name in another folder does not touch this folder.**
    #[gpui::test]
    fn a_format_of_another_folder_does_not_reach_this_folder(cx: &mut gpui::TestAppContext) {
        let base = std::env::temp_dir().join(format!("writer-two-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (a, b) = (base.join("去年"), base.join("今年"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(fdir(&a).join("通知文.toml"), "[スタイル.見出し1]\n大きさ = 21\n").unwrap();
        std::fs::write(fdir(&b).join("通知文.toml"), "[スタイル.見出し1]\n大きさ = 30\n").unwrap();
        std::fs::write(a.join("通知.adoc"), ":書式: 通知文\n\n== 見出し\n\n本文。\n").unwrap();
        std::fs::write(b.join("通知.adoc"), ":書式: 通知文\n\n== 見出し\n\n本文。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(b.join("通知.adoc"));
            this.ed.move_to(0, false);
            this.tweak_style(2);
            assert_eq!(h1_size(this), Some(32.0));
            this.open(a.join("通知.adoc"));
            assert_eq!(h1_size(this), Some(21.0), "the format of the other folder changed this one");
        });
        let _ = std::fs::remove_dir_all(&base);
    }

    /// **A format that is only in the shared folder is copied into the folder on save**, written
    /// complete, and the copy does not follow the shared file afterwards.
    #[gpui::test]
    fn a_shared_format_is_copied_into_the_folder_on_save(cx: &mut gpui::TestAppContext) {
        let name = format!("共有書式{}", std::process::id());
        let shared = ui::settings::dir().join("書式");
        std::fs::create_dir_all(&shared).unwrap();
        let shared_at = shared.join(format!("{name}.toml"));
        std::fs::write(&shared_at, "[スタイル.見出し1]\n大きさ = 27\n").unwrap();
        let dir = std::env::temp_dir().join(format!("writer-shared-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("配布.adoc");
        std::fs::write(&doc, format!(":書式: {name}\n\n== 見出し\n\n本文。\n")).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(doc.clone());
            assert_eq!(h1_size(this), Some(27.0), "the shared format is not worn: {}", this.status);
            assert_eq!(this.tmpl_path.as_deref(), Some(shared_at.as_path()));
            // Opening writes nothing into the folder
            assert!(!dir.join("書式").exists(), "opening made the folder");
            this.save_to(doc.clone());
            let copy = fdir(&dir).join(format!("{name}.toml"));
            assert!(copy.is_file(), "no copy on save: {}", this.status);
            assert_eq!(this.tmpl_path.as_deref(), Some(copy.as_path()), "the copy is not worn");
            assert!(this.status.to_string().contains(&name), "{}", this.status);
        });
        let copy = std::fs::read_to_string(fdir(&dir).join(format!("{name}.toml"))).unwrap();
        assert!(copy.contains("大きさ = 27"), "{copy}");
        assert!(copy.contains("[スタイル.横の区切り線]"), "the copy is not complete:\n{copy}");
        // The shared file changes; the folder keeps its look
        std::fs::write(&shared_at, "[スタイル.見出し1]\n大きさ = 50\n").unwrap();
        w.update(cx, |this, _cx| {
            this.open(doc.clone());
            assert_eq!(h1_size(this), Some(27.0), "the copy followed the shared file");
        });
        // The same document with no copy yet reads the new shared file
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&shared_at);
    }

    /// **The old forms are still read**: `:template:` and `:テンプレート:` for the name, the
    /// folder's `テンプレート.toml`, `名前.toml` beside the document, and the old shared place
    /// `~/.config/aiseed-office/templates/名前.toml`.
    #[gpui::test]
    fn the_old_forms_are_still_read(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-old-forms-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("テンプレート.toml"), "[スタイル.見出し1]\n大きさ = 31\n").unwrap();
        std::fs::write(dir.join("横.toml"), "[スタイル.見出し1]\n大きさ = 32\n").unwrap();
        let old_shared = ui::settings::dir().join("templates");
        std::fs::create_dir_all(&old_shared).unwrap();
        let shared_name = format!("旧共有{}", std::process::id());
        let shared_at = old_shared.join(format!("{shared_name}.toml"));
        std::fs::write(&shared_at, "[スタイル.見出し1]\n大きさ = 34\n").unwrap();
        let body = "== 見出し\n\n本文。\n";
        std::fs::write(dir.join("標準.adoc"), body).unwrap();
        std::fs::write(dir.join("a.adoc"), format!(":template: 横\n\n{body}")).unwrap();
        std::fs::write(dir.join("b.adoc"), format!(":テンプレート: 横\n\n{body}")).unwrap();
        std::fs::write(dir.join("c.adoc"), format!(":書式: 横\n\n{body}")).unwrap();
        std::fs::write(dir.join("d.adoc"), format!(":template: {shared_name}\n\n{body}")).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("標準.adoc"));
            assert_eq!(h1_size(this), Some(31.0), "the old folder file is not read");
            for f in ["a.adoc", "b.adoc", "c.adoc"] {
                this.open(dir.join(f));
                assert_eq!(h1_size(this), Some(32.0), "{f}: the old file beside the document");
            }
            this.open(dir.join("d.adoc"));
            assert_eq!(h1_size(this), Some(34.0), "the old shared place is not read");
            // Saving copies it into the folder's 書式 (the old shared place is a shared format)
            this.save_to(dir.join("d.adoc"));
            assert!(fdir(&dir).join(format!("{shared_name}.toml")).is_file(), "{}", this.status);
        });
        // The keys the author wrote are kept on save
        let d = std::fs::read_to_string(dir.join("d.adoc")).unwrap();
        assert!(d.contains(&format!(":template: {shared_name}")), "{d}");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&shared_at);
    }

    /// **New from template with an .adoc template**: the content comes with the name of the
    /// format, the document is untitled, and saving puts the format into the folder.
    #[gpui::test]
    fn new_from_an_adoc_template_carries_the_format_name(cx: &mut gpui::TestAppContext) {
        let name = format!("案内書式{}", std::process::id());
        let shared = ui::settings::dir().join("書式");
        std::fs::create_dir_all(&shared).unwrap();
        let shared_at = shared.join(format!("{name}.toml"));
        std::fs::write(&shared_at, "[スタイル.見出し1]\n大きさ = 26\n").unwrap();
        let dir = std::env::temp_dir().join(format!("writer-new-tmpl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("テンプレート")).unwrap();
        let tmpl = dir.join("テンプレート").join("案内.adoc");
        std::fs::write(&tmpl, format!(":書式: {name}\n\n== お知らせ\n\n決まった文章です。\n")).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.chosen_folder = Some(dir.clone());
            assert!(this.template_list().contains(&tmpl), "the .adoc template is not listed");
            this.new_from_template(tmpl.clone());
            assert_eq!(this.path, None, "the new document is not untitled");
            assert!(!this.dirty);
            assert_eq!(this.doc.format_name(), Some(name.as_str()));
            assert!(this.doc.body_text().contains("決まった文章です。"));
            assert_eq!(h1_size(this), Some(26.0), "the format is not worn: {}", this.status);
            let out = dir.join("新しい案内.adoc");
            this.save_to(out.clone());
            assert!(fdir(&dir).join(format!("{name}.toml")).is_file(), "{}", this.status);
            let saved = std::fs::read_to_string(&out).unwrap();
            assert!(saved.contains(&format!(":書式: {name}")), "{saved}");
        });
        // The template itself is not written over
        let t = std::fs::read_to_string(&tmpl).unwrap();
        assert!(t.contains("お知らせ"), "{t}");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&shared_at);
    }

    /// **New from an .adoc template whose format is only in the working folder** (`書式/` of the
    /// folder, nothing shared): the untitled document takes its look from the working folder, the
    /// folder it will be saved into.
    #[gpui::test]
    fn new_from_a_template_wears_the_format_of_the_working_folder(cx: &mut gpui::TestAppContext) {
        let name = format!("通知文{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("writer-new-tmpl-wf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("テンプレート")).unwrap();
        std::fs::write(fdir(&dir).join(format!("{name}.toml")), "[スタイル.見出し1]\n大きさ = 31\n").unwrap();
        let tmpl = dir.join("テンプレート").join("通知.adoc");
        std::fs::write(&tmpl, format!(":書式: {name}\n\n== お知らせ\n\n本文です。\n")).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.chosen_folder = Some(dir.clone());
            this.new_from_template(tmpl.clone());
            assert_eq!(this.path, None);
            assert_eq!(h1_size(this), Some(31.0), "the folder's format is not worn: {}", this.status);
            assert_eq!(this.tmpl_path.as_deref(), Some(fdir(&dir).join(format!("{name}.toml")).as_path()));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The fixture of the Save As tests: folder `a` holds the document and its format `名前` (size 26
    /// for a heading), folder `b` holds a format of the same name with the size `b_size` (None: none)
    fn format_fixture(this: &mut Writer, tag: &str, code: bool, b_size: Option<f32>) -> (PathBuf, PathBuf, String) {
        let name = format!("通知文{tag}{}", std::process::id());
        let root = std::env::temp_dir().join(format!("writer-fmt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::write(fdir(&a).join(format!("{name}.toml")), "[スタイル.見出し1]\n大きさ = 26\n").unwrap();
        std::fs::create_dir_all(&b).unwrap();
        if let Some(sz) = b_size {
            std::fs::write(fdir(&b).join(format!("{name}.toml")), format!("[スタイル.見出し1]\n大きさ = {sz}\n")).unwrap();
        }
        std::fs::write(a.join("文書.adoc"), format!(":書式: {name}\n\n== 見出し\n\n本文。\n")).unwrap();
        this.code_open = code;
        this.open(a.join("文書.adoc"));
        assert_eq!(this.code.is_some(), code);
        assert_eq!(this.format_name_now().as_deref(), Some(name.as_str()));
        (a, b, name)
    }

    /// **Save As into a folder with a format of the same name** (DESIGN, "別のフォルダーへ保存した
    /// ときの書式"). The same look: nothing is asked. Another look: the save waits; "use the
    /// folder's format" copies nothing; "copy under another name" copies `名前-2` and the saved
    /// document names it; cancelling saves nothing. Checked for the text view and the page view.
    #[gpui::test]
    fn save_as_into_a_folder_with_the_same_format_name(cx: &mut gpui::TestAppContext) {
        for code in [false, true] {
            let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
            w.update(cx, |this, _cx| {
                let size_of = |f: &std::path::Path| {
                    typeset::theme::read_theme(f).unwrap().styles.iter().find(|s| s.name == "見出し1").unwrap().size_pt
                };
                // The same look (a copy written complete is not byte-equal): nothing is asked
                let (a, b, name) = format_fixture(this, "same", code, None);
                typeset::theme::put_copy(&b, &name, &ui::settings::dir(), Some(&a)).unwrap();
                this.save_to(b.join("x.adoc"));
                assert!(this.fmt_ask.is_none(), "asked about a format with the same look");
                assert!(b.join("x.adoc").is_file(), "{}", this.status);

                // Another look: the save waits and nothing is written
                let (_, b, name) = format_fixture(this, "diff", code, Some(40.0));
                let theirs = fdir(&b).join(format!("{name}.toml"));
                let before = std::fs::read_to_string(&theirs).unwrap();
                this.save_to(b.join("x.adoc"));
                assert!(this.fmt_ask.is_some(), "not asked: {}", this.status);
                assert!(!b.join("x.adoc").exists(), "saved before the answer");
                // Cancel: nothing is saved
                this.format_answer(None);
                assert!(this.fmt_ask.is_none() && !b.join("x.adoc").exists());
                // Use the folder's format: no copy, and the folder's file stays
                this.save_to(b.join("x.adoc"));
                this.format_answer(Some(false));
                assert!(std::fs::read_to_string(b.join("x.adoc")).unwrap().contains(&format!(":書式: {name}")));
                assert_eq!(std::fs::read_to_string(&theirs).unwrap(), before, "the folder's format was changed");
                assert!(!fdir(&b).join(format!("{name}-2.toml")).exists(), "a copy was made");
                assert_eq!(this.path.as_deref(), Some(b.join("x.adoc").as_path()));

                // Copy under another name: `-2` is written, the document names it
                let (a, b, name) = format_fixture(this, "copy", code, Some(40.0));
                let theirs = fdir(&b).join(format!("{name}.toml"));
                let before = std::fs::read_to_string(&theirs).unwrap();
                this.save_to(b.join("y.adoc"));
                assert!(this.fmt_ask.is_some());
                this.format_answer(Some(true));
                let copy = fdir(&b).join(format!("{name}-2.toml"));
                assert!(copy.is_file(), "no copy: {}", this.status);
                assert_eq!(size_of(&copy), Some(26.0), "the copy has another look");
                assert_eq!(std::fs::read_to_string(&theirs).unwrap(), before, "the folder's format was changed");
                let saved = std::fs::read_to_string(b.join("y.adoc")).unwrap();
                assert!(saved.contains(&format!(":書式: {name}-2")), "{saved}");
                assert!(!saved.contains(&format!(":書式: {name}\n")), "{saved}");
                assert_eq!(this.format_name_now().as_deref(), Some(format!("{name}-2").as_str()));
                assert!(!this.dirty, "the document is still marked as changed");
                // A second copy takes `-3`
                let _ = std::fs::remove_dir_all(a.parent().unwrap());
            });
        }
    }

    /// **The format found for display is copied into the folder saved to.** An untitled document
    /// made from a template looks in the folder it will be saved into, then beside the template,
    /// then in the shared folder; on save the copy goes to the save folder. Checked for the text
    /// view (the .adoc opens beside its pages) and the page view.
    #[gpui::test]
    fn a_new_document_from_a_template_finds_its_format_and_copies_it_on_save(cx: &mut gpui::TestAppContext) {
        for code in [false, true] {
            let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
            w.update(cx, |this, _cx| {
                let pid = std::process::id();
                let size_of_h1 = |this: &Writer| {
                    if this.code.is_some() {
                        let th = this.job_now().unwrap().theme;
                        th.styles.iter().find(|s| s.name == "見出し1").and_then(|s| s.size_pt)
                    } else {
                        h1_size(this)
                    }
                };
                for (tag, place, size) in [("wf", 0, 31.0), ("tf", 1, 33.0), ("sh", 2, 35.0)] {
                    let name = format!("通知文{tag}{code}{pid}");
                    let root = std::env::temp_dir().join(format!("writer-newfmt-{tag}-{code}-{pid}"));
                    let _ = std::fs::remove_dir_all(&root);
                    let (work, tdir) = (root.join("work"), root.join("work").join("テンプレート"));
                    std::fs::create_dir_all(&tdir).unwrap();
                    let toml = format!("[スタイル.見出し1]\n大きさ = {size}\n");
                    let shared_at = ui::settings::dir().join("書式").join(format!("{name}.toml"));
                    match place {
                        0 => std::fs::write(fdir(&work).join(format!("{name}.toml")), &toml).unwrap(),
                        1 => std::fs::write(fdir(&tdir).join(format!("{name}.toml")), &toml).unwrap(),
                        _ => {
                            std::fs::create_dir_all(shared_at.parent().unwrap()).unwrap();
                            std::fs::write(&shared_at, &toml).unwrap();
                        }
                    }
                    let tmpl = tdir.join("通知.adoc");
                    std::fs::write(&tmpl, format!(":書式: {name}\n\n== お知らせ\n\n本文です。\n")).unwrap();
                    this.code_open = code;
                    this.chosen_folder = Some(work.clone());
                    this.path = None;
                    this.dirty = false;
                    this.new_from_template(tmpl.clone());
                    assert_eq!(this.path, None, "{tag}: not untitled");
                    assert_eq!(this.code.is_some(), code);
                    assert_eq!(size_of_h1(this), Some(size), "{tag} (code {code}): the format is not worn: {}", this.status);
                    // Saved into the working folder: the format is there afterwards
                    let out = work.join("通知.adoc");
                    this.save_to(out.clone());
                    assert!(this.fmt_ask.is_none());
                    let copy = fdir(&work).join(format!("{name}.toml"));
                    assert!(copy.is_file(), "{tag} (code {code}): no copy in the folder: {}", this.status);
                    assert!(std::fs::read_to_string(&out).unwrap().contains(&format!(":書式: {name}")));
                    // The template itself is not written over
                    assert!(std::fs::read_to_string(&tmpl).unwrap().contains("お知らせ"));
                    let _ = std::fs::remove_dir_all(&root);
                    let _ = std::fs::remove_file(&shared_at);
                }
            });
        }
    }

    /// **名指しがあれば、そちらが勝つ。** 書いてあることが決まりより強い。
    #[gpui::test]
    fn an_explicit_name_beats_the_folder_template(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-tmpl-win-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(fdir(&dir).join("標準.toml"), "[スタイル.見出し1]\n大きさ = 30\n").unwrap();
        std::fs::write(fdir(&dir).join("特別.toml"), "[スタイル.見出し1]\n大きさ = 40\n").unwrap();
        let doc = dir.join("案内.adoc");
        std::fs::write(&doc, ":書式: 特別\n\n== 見出し\n\n本文。\n").unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(doc.clone());
            let c = typeset::theme::compose(&this.doc, &this.tmpl);
            let ps: Vec<_> = c.paragraphs().collect();
            assert_eq!(ps[0].runs[0].size_pt, Some(40.0), "名指しが負けた");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 合成は**写しの上**で行う — 紙面には見出しの大きさが乗るが、
    /// 保存される意味の側は無指定のまま
    #[gpui::test]
    fn composition_touches_only_the_page_not_the_text(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-adoc2-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本2.adoc");
        std::fs::write(&path, "== 見出し\n\n本文。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            let ps: Vec<_> = this.doc.paragraphs().collect();
            assert_eq!(ps[0].runs[0].size_pt, None, "意味の側は無指定のまま");
            // 合成した写しでは見出しが 16pt(既定テンプレート)
            let c = typeset::theme::compose(&this.doc, &this.tmpl);
            let cps: Vec<_> = c.paragraphs().collect();
            assert_eq!(cps[0].runs[0].size_pt, Some(16.0), "合成で見た目が乗らない");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A distributed template is never rewritten.** When it is edited, the distributed
    /// file stays as it is, a copy is made next to the document, and the status bar says
    /// that a copy was made. The owner decided on 2026-09-02 that writing is implemented,
    /// which replaced the 2026-08-18 test that nothing is written.
    #[gpui::test]
    fn a_distributed_template_gets_a_copy_next_to_the_document(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-tmpl-{}", std::process::id()));
        let distributor = dir.join("配り元");
        let _ = std::fs::create_dir_all(&distributor);
        let original = "# 配られた物\n[スタイル.本文]\n大きさ = 11\n";
        let far = distributor.join("社内標準.toml");
        std::fs::write(&far, original).unwrap();
        let doc = dir.join("報告.adoc");
        // 題は付けない(付けると 0 番の段落が「表題」になり、本文を直す試験にならない)
        std::fs::write(&doc, ":書式: 社内標準\n\n本文です。\n").unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(doc.clone());
            // 置き場(~/.config)を試験で触らないので、配り元の物を着た形にする
            this.tmpl = typeset::theme::read_theme(&far).unwrap();
            this.tmpl_path = Some(far.clone());
            this.ed.move_to(0, false);
            this.tweak_style(1);
            let s = this.status.to_string();
            assert!(s.contains("写し"), "写しを作ったことを言っていない: {s}");
            assert!(s.contains("配り元"), "配り元を言っていない: {s}");
            // 以後はこの文書だけ写しを見る
            assert_eq!(this.tmpl_path.as_deref(), Some(dir.join("書式/社内標準.toml").as_path()),
                       "写しを着ていない");
            assert_eq!(this.tmpl.style("本文").and_then(|d| d.size_pt), Some(12.0));
            // 2回目は写しをその場で直す(写しの写しは作らない)
            this.tweak_style(1);
            let s = this.status.to_string();
            assert!(!s.contains("写し"), "2回目も写しを作った: {s}");
            assert_eq!(this.tmpl.style("本文").and_then(|d| d.size_pt), Some(13.0));
        });
        // 配り元はそのまま、隣に写し
        assert_eq!(std::fs::read_to_string(&far).unwrap(), original, "配られた側が書き替わった");
        let copy = std::fs::read_to_string(dir.join("書式/社内標準.toml")).expect("隣に写しが無い");
        assert!(copy.contains("[スタイル.見出し1]"), "写しがそれだけで決まる形になっていない:\n{copy}");
        assert!(copy.contains("大きさ = 13"), "写しに書かれていない:\n{copy}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **名前の変更。** テンプレートの節と、本文の段落・字の名指しの両方が
    /// 新しい名前になる。役割の名前と既にある名前は断る(2026-09-02)。
    #[gpui::test]
    fn renaming_a_style_changes_the_template_and_the_text(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-rename-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let at = fdir(&dir).join("標準.toml");
        std::fs::write(&at, "[スタイル.見た目1]\n大きさ = 14\n\n[スタイル.註記]\n斜体 = true\n").unwrap();
        let path = dir.join("見本.adoc");
        std::fs::write(&path, "[.見た目1]\nひとつめの段落。\n\nふたつめは [.見た目1]#字# に付く。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            let ps: Vec<_> = this.doc.paragraphs().collect();
            assert_eq!(ps[0].style_id.as_deref(), Some("見た目1"), "見本の前提");
            assert!(ps[1].runs.iter().any(|r| r.fmt.style_id.as_deref() == Some("見た目1")), "字の名指しの前提");
            this.ed.move_to(0, false);

            // 既にある名前は断る
            this.style_rename_start();
            assert_eq!(this.style_new.as_ref().map(|d| d.name.as_str()), Some("見た目1"));
            this.style_ed = typeset::Editor::new("註記");
            this.style_commit();
            assert!(this.status.to_string().contains("既にあります"), "{}", this.status);
            assert!(this.tmpl.style("見た目1").is_some(), "断ったのに変えた");

            // 変える
            this.style_rename_start();
            this.style_ed = typeset::Editor::new("小見出し");
            this.style_commit();
            let s = this.status.to_string();
            assert!(s.contains("「見た目1」を「小見出し」に"), "{s}");
            assert_eq!(this.tmpl.style("小見出し").and_then(|d| d.size_pt), Some(14.0));
            assert!(this.tmpl.style("見た目1").is_none());
            let ps: Vec<_> = this.doc.paragraphs().collect();
            assert_eq!(ps[0].style_id.as_deref(), Some("小見出し"), "段落の名指しが変わらない");
            assert!(ps[1].runs.iter().any(|r| r.fmt.style_id.as_deref() == Some("小見出し")),
                    "字の名指しが変わらない");
            assert!(!ps[1].runs.iter().any(|r| r.fmt.style_id.as_deref() == Some("見た目1")));

            // 役割の名前は変えられない
            this.wear_style("本文");
            this.style_rename_start();
            assert!(this.style_new.is_none(), "役割の名前で欄が開いた");
            assert!(this.status.to_string().contains("役割"), "{}", this.status);
        });
        let file = std::fs::read_to_string(&at).unwrap();
        assert!(file.contains("[スタイル.小見出し]"), "節の名前が変わっていない:\n{file}");
        assert!(!file.contains("[スタイル.見た目1]"), "古い節が残った:\n{file}");
        assert!(file.contains("斜体 = true"), "別の節が消えた:\n{file}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **字を選んでいれば、右パネルのスタイルは字に掛かる**(2026-09-02)。
    /// 役割の名前は選んでいても段落に掛かる。
    #[gpui::test]
    fn wearing_a_named_style_with_a_selection_applies_to_the_text(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-charstyle-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(fdir(&dir).join("標準.toml"), "[スタイル.強め]\n色 = \"C00000\"\n").unwrap();
        let path = dir.join("見本.adoc");
        std::fs::write(&path, "本文の字です。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            this.ed.move_to(0, false);
            this.ed.move_to("本文".len(), true);
            assert_eq!(this.selected_char_style(), None);
            this.wear_style("強め");
            let ps: Vec<_> = this.doc.paragraphs().collect();
            assert_eq!(ps[0].style_id, None, "段落に掛かった(字に掛かるはず)");
            assert_eq!(ps[0].runs[0].fmt.style_id.as_deref(), Some("強め"), "字に掛かっていない");
            assert!(ps[0].runs.len() >= 2, "選んだ字だけに掛かっていない");
            assert!(this.status.to_string().contains("選んだ字"), "{}", this.status);
            this.ed.move_to(0, false);
            this.ed.move_to("本文".len(), true);
            assert_eq!(this.selected_char_style().as_deref(), Some("強め"), "面に出す名前が取れない");
            // 役割の名前は段落に
            this.wear_style("見出し1");
            let ps: Vec<_> = this.doc.paragraphs().collect();
            assert_eq!(ps[0].style, typeset::ParaStyle::Heading(1));
            // 保存すると `[.強め]#字#` になる
            this.save_to(path.clone());
            let back = std::fs::read_to_string(&path).unwrap();
            assert!(back.contains("[.強め]#本文#") || back.contains("[.強め]##本文##"),
                    "字のスタイルが保存で消えた: {back}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **adoc 形式にすると、隣に .adoc と .toml が書かれ、保存先が .adoc になる。**
    /// 元の docx は変わらず、書いた .adoc は開き直せる(2026-09-02)。
    #[gpui::test]
    fn distilling_writes_adoc_and_toml_and_reopens(cx: &mut gpui::TestAppContext) {
        let src = ["../sample/カタログ.docx", "../sample/議事録.docx", "../sample/送付状.docx"]
            .iter()
            .map(std::path::Path::new)
            .find(|p| p.exists());
        let Some(src) = src else {
            eprintln!("見本の docx が無いので飛ばす");
            return;
        };
        let dir = std::env::temp_dir().join(format!("writer-distill-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let docx = dir.join("報告書.docx");
        std::fs::copy(src, &docx).unwrap();
        let docx_bytes = std::fs::read(&docx).unwrap();
        let adoc = dir.join("報告書.adoc");
        let toml = dir.join("書式/報告書.toml");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(docx.clone());
            this.distill_now();
            assert!(this.native);
            assert_eq!(this.path.as_deref(), Some(adoc.as_path()), "保存先が .adoc になっていない");
            assert!(adoc.is_file(), "本文が書かれていない: {}", this.status);
            assert!(toml.is_file(), "テンプレートが書かれていない: {}", this.status);
            assert_eq!(this.tmpl_path.as_deref(), Some(toml.as_path()));
            assert!(!this.dirty, "書いた直後なのに変更ありのまま");
            let s = this.status.to_string();
            assert!(s.contains("報告書.toml") && s.contains("報告書.adoc"), "書いた先を言っていない: {s}");
            // Ctrl+S は .adoc を書き、docx は触らない
            this.doc.push_para(typeset::Paragraph::default());
            this.save_to(adoc.clone());
            assert_eq!(std::fs::read(&docx).unwrap(), docx_bytes, "元の docx が書き替わった");
        });
        // 開き直す — テンプレートが見つかる
        let w2 = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w2.update(cx, |this, _cx| {
            this.open(adoc.clone());
            assert!(this.native);
            assert_eq!(this.doc.template.as_deref(), Some("報告書"));
            assert_eq!(this.tmpl_path.as_deref(), Some(toml.as_path()), "隣の toml を着ていない: {}", this.status);
            let s = this.status.to_string();
            assert!(!s.contains("見つからない"), "テンプレートが見つからないと言った: {s}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A broken `テンプレート-印刷.toml` is reported in the status bar when the file is
    /// opened** (2026-09-02). Falling back to `テンプレート.toml` silently leaves the
    /// person who put the file there knowing only that it does not work.
    #[gpui::test]
    fn a_broken_print_template_is_reported_when_opening(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-brokenprint-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("テンプレート-印刷.toml"), "[知らない節]\nx = 1\n").unwrap();
        let path = dir.join("見本.adoc");
        std::fs::write(&path, "本文。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            let s = this.status.to_string();
            assert!(s.contains("テンプレート-印刷.toml"), "壊れたファイルを言っていない: {s}");
            assert!(s.contains("読めない"), "読めないことを言っていない: {s}");
            assert!(this.notes.iter().any(|n| n.contains("テンプレート-印刷.toml")), "帳簿に無い");
            // 紙面の組みは印刷用を使わず、画面の物に落ちる
            assert!(this.print_layout().is_none(), "壊れた印刷用を使った");
            assert_eq!(this.purpose_template_error("web"), None);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **Saving as adoc puts the images alongside the file.**
    ///
    /// adoc points at images by path, so without a path the pictures are lost on save
    /// (an image inserted from the screen has no path).
    #[gpui::test]
    fn saving_as_adoc_puts_the_images_alongside(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-adocimg-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let out = dir.join("絵入り.adoc");
        w.update(cx, |this, _cx| {
            let mut d = typeset::Document::default();
            let mut p = typeset::Paragraph::default();
            p.images_new.push(typeset::InlineImage { shape: None,
                bytes: std::sync::Arc::new(vec![0x89, b'P', b'N', b'G', 9]),
                w_mm: 30.0,
                h_mm: 20.0,
                tex: None,
                src: None,
                off: 0,
                fill: None,
                parts: Vec::new(), valign: Default::default(),
            });
            d.push_para(p);
            this.set_doc(d);
            this.save_adoc_to(&out).expect("保存できない");
        });
        let src = std::fs::read_to_string(&out).expect("adoc が無い");
        assert!(src.contains("image::images/図1.png[]"), "画像が本文に出ていない:\n{src}");
        assert!(dir.join("images/図1.png").is_file(), "画像のファイルが隣に無い");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **目次のページ番号は紙で数える。** 画面と紙が違ってもよい形にしたので
    /// (2026-08-18)、数える所だけは紙に合わせないと嘘の目次になります。
    #[gpui::test]
    fn toc_page_numbers_are_counted_on_paper(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-toc-print-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        // 画面は A4、紙は小さい(B5 の半分ほど)ので、紙のほうが枚数が増える
        std::fs::write(fdir(&dir).join("標準.toml"), "[ページ]\n用紙 = \"A4\"\n").unwrap();
        std::fs::write(
            fdir(&dir).join("標準-印刷.toml"),
            "[ページ]\n用紙 = \"A4\"\n余白 = 90\n",
        )
        .unwrap();
        let doc = dir.join("章.adoc");
        let mut src = String::from("== 一つ目\n\n");
        for _ in 0..40 {
            src.push_str("本文の行です。ここは紙の枚数を増やすための行です。\n\n");
        }
        src.push_str("== 二つ目\n\n終わり。\n");
        std::fs::write(&doc, &src).unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(doc.clone());
            let screen = this.total_pages();
            let paper = this.print_layout().expect("印刷用が読めない");
            let (pages, _) = paper::paginate(&paper.0, paper::Paper::uniform(paper.1.w_mm, paper.1.h_mm, paper.1.left_mm ));
            let paper_pages = pages.iter().copied().max().unwrap_or(1);
            assert!(paper_pages > screen, "紙のほうが枚数が多い形になっていない({paper_pages} と {screen})");
            // 最後の見出しのページ番号は**紙の**枚数(画面の枚数ではない)
            let tail_of = this.doc.body_text().len();
            assert_eq!(this.page_of_byte()(tail_of), paper_pages,
                       "目次が画面の枚数で数えている");
            // The number printed on the page is the number of its section's numbering
            // (`w:pgNumType`, ECMA-376 17.6.12): the sheet count here, and from 5 when
            // the document says it starts at 5
            assert_eq!(this.page_label_of_byte()(tail_of), paper_pages.to_string());
            this.doc.page_start = Some(5);
            assert_eq!(this.page_label_of_byte()(tail_of), (paper_pages + 4).to_string(),
                       "a document that numbers its pages from 5");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The page numbers of an inserted table of contents end at one x whatever the level
    /// (a right tab stop with a dot leader at the text width, ECMA-376 17.3.1.37 and
    /// 17.3.1.38), and the dot leader is drawn.
    #[gpui::test]
    fn toc_page_numbers_share_one_right_edge(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-toc-edge-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let doc = dir.join("toc.adoc");
        std::fs::write(&doc, "== One\n\ntext\n\n=== Two\n\ntext\n\n==== Three\n\ntext\n\n== Four\n\ntext\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.open(doc.clone());
            this.ed.move_to(0, false);
            this.run_cmd("toc-update", cx);
            let tocs: Vec<&typeset::Paragraph> = this.doc.paragraphs()
                .filter(|p| matches!(p.style, typeset::ParaStyle::Toc(_))).collect();
            assert!(tocs.len() >= 3, "no toc entries");
            let mut at = 0usize;
            let mut starts = Vec::new();
            for p in this.doc.paragraphs() {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                if matches!(p.style, typeset::ParaStyle::Toc(_)) {
                    starts.push(at);
                }
                at += len + 1;
            }
            let mut edges = Vec::new();
            for line in this.page.lines.iter().filter(|l| l.from_body && starts.contains(&l.byte0)) {
                let last = line.cells.iter().rev().find(|c| c.w_mm > 0.0).unwrap();
                edges.push(last.x_mm + last.w_mm);
                assert!(line.cells.iter().any(|c| c.ch == '.'), "no dot leader");
            }
            assert_eq!(edges.len(), starts.len(), "a toc entry wrapped or is missing");
            let (lo, hi) = edges.iter().fold((f32::MAX, f32::MIN), |(a, b), e| (a.min(*e), b.max(*e)));
            assert!(hi - lo < 0.1, "the right edges differ: {edges:?}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **ページの飾りはテンプレートが持てる**(2026-08-18)。
    /// ヘッダー・フッター・透かし・ページの色・縦書きを adoc の文書に付けられます。
    #[gpui::test]
    fn the_templates_page_decoration_takes_effect(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-kazari-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(
            fdir(&dir).join("標準.toml"),
            "[ページ]\nヘッダー = \"社内資料\"\nフッター = \"- {ページ} -\"\n\
             透かし = \"社外秘\"\nページの色 = \"FFFDF5\"\n",
        )
        .unwrap();
        let doc = dir.join("報告.adoc");
        std::fs::write(&doc, "本文です。\n").unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(doc.clone());
            // 飾りは画面に出る
            let h: String = this.header_lines.iter().flatten()
                .flat_map(|l| l.cells.iter()).map(|c| c.ch).collect();
            assert!(h.contains("社内資料"), "ヘッダーが出ていない: {h:?}");
            assert_eq!(this.dress_page.0.as_deref(), Some("社外秘"), "透かしが効いていない");
            assert_eq!(this.dress_page.1.as_deref(), Some("FFFDF5"), "ページの色が効いていない");
            // **本文は意味だけのまま**(保存に漏れない)
            assert!(this.doc.header.paragraphs.is_empty(), "本文に飾りが入った");
            assert!(this.doc.watermark.is_none(), "本文に透かしが入った");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **書き出し先ごとにテンプレートを持てる。** 混ぜないので、一度に効くのは
    /// 1枚のまま(発注者 2026-08-18「表示用、印刷用、Web用、アプリ用と複数の
    /// テンプレートを持つのも悪くないのでは」)。
    #[gpui::test]
    fn each_export_target_uses_its_own_template(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-web-tmpl-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        // 画面は紙の幅、Web は横幅可変
        std::fs::write(fdir(&dir).join("標準.toml"), "[スタイル.見出し1]\n大きさ = 18\n").unwrap();
        std::fs::write(
            fdir(&dir).join("標準-web.toml"),
            "[組み方]\n横幅 = \"可変\"\n区切り = \"なし\"\n\n[スタイル.見出し1]\n大きさ = 30\n",
        )
        .unwrap();
        let doc = dir.join("案内.adoc");
        std::fs::write(&doc, "== 見出し\n\n本文。\n").unwrap();
        let out = dir.join("案内.html");

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(doc.clone());
            // 画面はフォルダの書式(18pt)
            let c = typeset::theme::compose(&this.doc, &this.tmpl);
            assert_eq!(c.paragraphs().next().unwrap().runs[0].size_pt, Some(18.0));
            this.write_html(&out);
        });
        let html = std::fs::read_to_string(&out).expect("HTML が無い");
        // 書き出しは Web 用(30pt・横幅可変)
        assert!(html.contains("font-size:30pt"), "Web 用の書式が効いていない:\n{html}");
        assert!(html.contains("max-width"), "横幅可変が効いていない");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **Exporting to HTML puts the images alongside the file.**
    ///
    /// HTML refers to images by relative path, so writing the HTML alone shows no
    /// pictures (added on 2026-08-17, while making the four screens consistent).
    #[gpui::test]
    fn html_export_puts_the_images_alongside(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-html-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let out = dir.join("文書.html");
        w.update(cx, |this, _cx| {
            let mut d = typeset::Document::default();
            let mut p = typeset::Paragraph::default();
            p.images_new.push(typeset::InlineImage { shape: None,
                bytes: std::sync::Arc::new(vec![0x89, b'P', b'N', b'G', 1, 2]),
                w_mm: 30.0,
                h_mm: 20.0,
                tex: None,
                src: None,
                off: 0,
                fill: None,
                parts: Vec::new(), valign: Default::default(),
            });
            d.push_para(p);
            this.set_doc(d);
            this.write_html(&out);
        });
        let html = std::fs::read_to_string(&out).expect("HTML が無い");
        assert!(html.contains("src=\"images/図1.png\""), "画像を参照していない:\n{html}");
        assert!(dir.join("images/図1.png").is_file(), "画像のファイルが隣に無い");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// **文章の中の表でセル関数が使える**(2026-08-19、エンジンの統一 3段目)。
///
/// 画面には答えが出て、`self.doc`(意味の正本)には式が残る。
/// 保存されるのは意味だけ、という決めをここで縛る
#[cfg(test)]
#[allow(non_snake_case)]
mod table_formula {
    use crate::*;

    fn doc_with_ledger() -> Document {
        let cell = |s: &str| typeset::Cellbox {
            paragraphs: Document::plain(s).paragraphs().cloned().collect(),
            ..Default::default()
        };
        let mut d = Document::plain("売上のまとめ");
        d.blocks.push(typeset::Block::Table(typeset::Table {
            rows: vec![
                vec![cell("品名"), cell("金額")],
                vec![cell("机"), cell("1200")],
                vec![cell("椅子"), cell("800")],
                vec![cell("合計"), cell("=SUM(B2:B3)")],
            ],
            header_row: true,
            ..Default::default()
        }));
        d
    }

    /// 組んだ紙面に**答えの字**が出ていること(式の字ではなく)
    #[gpui::test]
    fn the_answer_reaches_the_screen(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.doc = doc_with_ledger();
            this.relayout();

            let text: String = this.page.lines.iter().flat_map(|l| l.cells.iter().map(|c| c.ch)).collect();
            assert!(text.contains("2000"), "答えが紙面に出ていない: {text}");
            assert!(!text.contains("SUM"), "式の字がそのまま出ている: {text}");
        });
    }

    /// **正本は式のまま。** 画面に答えを出しても、保存される意味は変わらない
    #[gpui::test]
    fn the_source_stays_a_formula(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.doc = doc_with_ledger();
            this.relayout();

            let t = this.doc.tables().next().expect("表が消えた");
            assert_eq!(
                typeset::paras_text(&t.rows[3][1].paragraphs),
                "=SUM(B2:B3)",
                "正本まで答えで塗り潰した"
            );
            // 書き出す adoc にも式が残る
            let src = typeset::adoc::write(&this.doc);
            assert!(src.contains("=SUM(B2:B3)"), "保存の字に式が残っていない:\n{src}");
        });
    }
}

/// **1つのファイルに文書を何枚も**(2026-08-19 発注者「同時に送付する
/// 請求書の原稿をまとめて保存する場合につかいます」)。
#[cfg(test)]
#[allow(non_snake_case)]
mod bundles_the_invoices {
    use crate::*;

    fn three_sheets() -> String {
        "[discrete]\n= 請求書 山田商店\n\n金額 12,000 円\n\n\
         [discrete]\n= 請求書 鈴木工業\n\n金額 8,400 円\n\n\
         [discrete]\n= 請求書 佐藤商会\n\n金額 3,300 円\n".into()
    }

    #[gpui::test]
    fn opens_three_files_and_switches_between_them(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-many-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("請求書.adoc");
        std::fs::write(&p, three_sheets()).unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(p.clone());
            assert_eq!(this.doc_count(), 3, "文書の枚数が合わない");
            assert_eq!(this.doc_name(0), "請求書 山田商店");
            assert_eq!(this.doc_name(2), "請求書 佐藤商会");
            // いまは1枚目
            assert!(this.doc.body_text().contains("12,000"), "{:?}", this.doc.body_text());

            // 3枚目へ行く
            this.show_doc(2);
            assert_eq!(this.doc_at, 2);
            assert!(this.doc.body_text().contains("3,300"), "{:?}", this.doc.body_text());
            // 戻る
            this.show_doc(0);
            assert!(this.doc.body_text().contains("12,000"));
            // From a cell of a table: the text of the next document is not written into its cells
            this.doc.blocks.push(typeset::Block::Table(typeset::Table { rows: vec![vec![Default::default()]], ..Default::default() }));
            this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
            this.show_doc(2);
            assert_eq!((this.target, this.ed.text().to_string()), (Target::Body, this.doc.body_text()));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file with several titles (a change log) that is opened, looked through and saved has the
    /// bytes it had
    #[gpui::test]
    fn a_file_with_several_titles_is_saved_as_it_was(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-many4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("log.adoc");
        let src = "= Log 2\n:x: 1\n\n[%header,cols=\"1,^2\"]\n|===\n|a\n|b\n\n|c\n|d\n|===\n\n\n= Log 1\n\n* one\n  goes on\n*  two\n";
        std::fs::write(&p, src).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(p.clone());
            assert_eq!(this.doc_count(), 2);
            this.show_doc(1);
            this.save_adoc_to(&p).expect("save");
            assert_eq!(std::fs::read_to_string(&p).unwrap(), src);
            this.show_doc(0);
            this.save_adoc_to(&p).expect("save");
            assert_eq!(std::fs::read_to_string(&p).unwrap(), src);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **保存すると3枚とも残る。** 見ていない文書を落とさない
    #[gpui::test]
    fn saving_keeps_all_three_files(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-many2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("請求書.adoc");
        std::fs::write(&p, three_sheets()).unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(p.clone());
            this.show_doc(1); // 2枚目を見ている状態で保存
            let order = this.docs_for_save();
            assert_eq!(order.len(), 3, "保存の並びが3枚でない");
            assert_eq!(order[0].props.title, "請求書 山田商店");
            assert_eq!(order[1].props.title, "請求書 鈴木工業");
            assert_eq!(order[2].props.title, "請求書 佐藤商会");
            // いま見ている2枚目の中身が入っていること
            assert!(order[1].body_text().contains("8,400"));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 1枚だけのファイルはタブを出さない(何も選べないタブは邪魔)
    #[gpui::test]
    fn a_single_file_shows_no_tabs(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-many3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("報告.adoc");
        std::fs::write(&p, "= 報告書\n\n本文です。\n").unwrap();

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(p.clone());
            assert_eq!(this.doc_count(), 1, "1枚のはずが {} 枚", this.doc_count());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// **ファイルを何枚も開く**(2026-08-19 発注者「Zed と同じように複数
/// ファイルを開くことができるようにして」)。
#[cfg(test)]
#[allow(non_snake_case)]
mod opens_several_files {
    use crate::*;

    /// 試験ごとに**別のフォルダ**を作ります。同じ名前にすると、片方の
    /// 後片づけがもう片方の足元を消します(2026-08-19 に踏みました)
    fn place(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("jo-tabs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, body) in [("甲.adoc", "= 甲\n\nあ。\n"), ("乙.adoc", "= 乙\n\nい。\n")] {
            std::fs::write(dir.join(n), body).unwrap();
        }
        dir
    }

    #[gpui::test]
    fn opens_two_files_and_switches_between_them(cx: &mut gpui::TestAppContext) {
        let dir = place("go");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(dir.join("甲.adoc"));
            assert_eq!(this.file_count(), 1, "1枚目はタブを増やさない");

            this.open_in_tab(dir.join("乙.adoc"));
            assert_eq!(this.file_count(), 2);
            assert_eq!(this.file_at, 1);
            assert_eq!(this.file_name(0), "甲");
            assert_eq!(this.file_name(1), "乙");
            assert!(this.doc.body_text().contains("い。"), "{:?}", this.doc.body_text());

            // 1枚目へ戻る
            this.show_file(0);
            assert!(this.doc.body_text().contains("あ。"), "{:?}", this.doc.body_text());
            assert_eq!(this.path.as_deref(), Some(dir.join("甲.adoc").as_path()));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **同じファイルを二重に開かない。** どちらを保存したのか分からなくなる
    #[gpui::test]
    fn the_same_file_is_not_opened_twice(cx: &mut gpui::TestAppContext) {
        let dir = place("nijuu");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(dir.join("甲.adoc"));
            this.open_in_tab(dir.join("乙.adoc"));
            this.open_in_tab(dir.join("甲.adoc"));
            assert_eq!(this.file_count(), 2, "二重に開いた");
            assert_eq!(this.file_at, 0, "先に開いていたタブへ行っていない");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **書きかけのタブは閉じない。** 黙って捨てない
    #[gpui::test]
    fn a_tab_with_unsaved_work_does_not_close(cx: &mut gpui::TestAppContext) {
        let dir = place("kakikake");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(dir.join("甲.adoc"));
            this.open_in_tab(dir.join("乙.adoc"));
            this.dirty = true;
            assert!(!this.close_file(1), "書きかけなのに閉じた");
            assert_eq!(this.file_count(), 2);
            // 書きかけでなければ閉じる
            this.dirty = false;
            assert!(this.close_file(1));
            assert_eq!(this.file_count(), 1);
            assert!(this.doc.body_text().contains("あ。"), "残った側が違う");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// タブごとに**別の書きかけの印**を持つ
    #[gpui::test]
    fn the_unsaved_mark_is_per_tab(cx: &mut gpui::TestAppContext) {
        let dir = place("shirushi");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(dir.join("甲.adoc"));
            this.open_in_tab(dir.join("乙.adoc"));
            this.dirty = true; // 乙 が書きかけ
            this.show_file(0);
            assert!(!this.dirty, "甲 まで書きかけになった");
            assert!(this.file_dirty(1), "乙 の書きかけが消えた");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod file_menu_tests {
    use crate::*;

    /// **いま押せるかが、状況で変わる**(2026-08-21 の B-5)。表の同じ試験と対。
    #[gpui::test]
    fn the_enabled_state_depends_on_the_situation(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            // 目次を入れていなければ「目次の更新」は押せない
            assert!(!this.can_press("toc-update"), "目次が無いのに押せる");
            // 見出しを立ててから目次を入れると押せる
            this.set_doc(typeset::adoc::parse("= 題\n\n== 第1章\n\n本文。\n").expect("読めない"));
            this.run_cmd("toc-update", cx);
            assert!(this.can_press("toc-update"), "目次を入れたのに押せない");
            // コメントの削除は、いまの段落にコメントが付いているときだけ
            assert!(!this.can_press("co-delcomment"), "コメントが無いのに押せる");
        });
    }

    /// **並びと押せるかを縛る**(統合の段8 の1)。calc の同じ試験と対。
    #[gpui::test]
    fn the_file_menu_order_and_enabled_state_are_unchanged(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let items = this.file_menu();
            let ids: Vec<&str> = items.iter().map(|i| i.id).collect();
            assert_eq!(ids, vec![
                // Euro-Office's order first, then what this program adds in a group of its own
                "f-back", "f-new", "f-tpl", "f-open", "f-recent",
                "f-save", "f-saveas", "f-export", "f-print", "f-protect",
                "f-info", "f-quit",
                "f-folder", "f-find", "f-download", "f-upload", "f-url", "f-recover", "f-merge", "f-html", "f-distill", "f-style", "f-savetpl", "f-place",
                "f-opts", "f-about", "f-help", "f-req",
            ]);
            let below: Vec<&str> = items.iter().filter(|i| i.tail).map(|i| i.id).collect();
            assert_eq!(below, vec!["f-opts", "f-about", "f-help", "f-req"]);
        });
    }

    /// **17 個は表の画面と同じ id。** ここがずれると aiseed-office が
    /// 1枚のページを描けない(段8 の2)
    #[gpui::test]
    fn shared_items_use_the_same_ids_as_the_sheet_app(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let prose: Vec<&str> = this.file_menu().iter().map(|i| i.id).collect();
            for id in ["f-back", "f-new", "f-tpl", "f-open", "f-recent", "f-find",
                       "f-save", "f-saveas", "f-print", "f-html", "f-protect",
                       "f-info", "f-place", "f-quit", "f-opts", "f-about", "f-help", "f-req"] {
                assert!(prose.contains(&id), "共通のはずの {id} が無い");
            }
        });
    }

    /// **「保護する」は保護タブへ移る。** 文章の側はファイルのページに保護の
    /// 面を持たないので、リボンの保護タブへ飛ぶのが約束(ui::filemenu)。
    /// 2026-08-26 に骨組みの段名が英語になった後も「保護」で探していて、
    /// 押しても何も起きなかった(2026-09-02 の突き合わせで発見)
    #[gpui::test]
    fn protect_in_the_file_page_jumps_to_the_protection_tab(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.tab = 0;
            this.file_menu_click("f-protect", cx);
            assert_eq!(ui::ribbon::skeleton()[this.tab].name, "Protection", "保護タブへ移らない");
        });
    }

    #[gpui::test]
    fn the_item_for_the_visible_pane_is_marked(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.file_menu_click("f-recent", cx);
            let on: Vec<&str> =
                this.file_menu().iter().filter(|i| i.on).map(|i| i.id).collect();
            assert_eq!(on, vec!["f-recent"]);
        });
    }
}

#[cfg(test)]
mod autocorrect_tests {
    use crate::*;

    /// **数学オートコレクトは文章でも効く**(2026-08-20 発注者「双方でできる
    /// ようにしたいです」)。仕掛けは前から `ui::handler` の共通の物で、
    /// 表だけが名乗り出ていた
    #[gpui::test]
    fn spelling_is_replaced_by_the_symbol_in_the_body(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            assert!(this.autocorrect, "既定で入になっていない");
            assert!(ui::HasEditor::math_autocorrect(this), "本文で掛からない");
        });
    }

    /// **掛けない所**。検索の欄で替わると探せなくなり、数式の小窓で替わると
    /// TeX の綴りが壊れる
    #[gpui::test]
    fn shortcuts_do_not_fire_in_the_search_box_or_equation_dialog(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.find_open = true;
            this.find_focus = true;
            assert!(!ui::HasEditor::math_autocorrect(this), "探す欄で掛かる");
            this.find_open = false;
            this.eq_open = true;
            assert!(!ui::HasEditor::math_autocorrect(this), "数式の小窓で掛かる");
        });
    }

    /// **画面の明暗も双方でできる**(2026-08-20 発注者)。
    ///
    /// 文章は `dark` の欄を前から持っていたのに**設定に行が無く、控えても
    /// いなかった**ので、開き直すと明るさが戻っていた。表と同じ器
    /// (`theme`)を見る。
    ///
    /// *控えるかどうかは呼ぶ側が渡す* — `cfg!(test)` はクレートごとに
    /// 決まるので、`ui` の中で見ても**アプリの試験中は偽**になり、
    /// 本物の `settings.toml` を書き換えてしまう(2026-08-20 に実際にやった)
    #[gpui::test]
    fn light_and_dark_read_the_same_container_as_the_sheet_app(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            assert_eq!(this.dark, ui::dark_at_start(), "起動のときに器を見ていない");
            // **控えない**で入切だけを見る(本物の設定に触らない)
            let (on, msg) = ui::toggle_dark(this.dark, false);
            assert_ne!(on, this.dark, "入切が効かない");
            assert!(!msg.is_empty(), "何をしたか言っていない");
        });
    }

    /// **器は表と同じ1つの綴り**(`math_autocorrect`)。
    ///
    /// *入切そのものは試験しません。* `ui::toggle_math_autocorrect` は
    /// `settings.toml` に書くので、試験から呼ぶと**発注者の本物の設定を
    /// 書き換えます**(2026-08-20 に実際にやった)。ここでは
    /// 「読む側が表と同じ綴りを見ている」ことだけを確かめます
    #[gpui::test]
    fn the_container_uses_the_same_layout_as_the_sheet_app(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            // 設定が無いときの既定は「入」(表と同じ)
            let holder = ui::settings::get("math_autocorrect");
            let want = holder.map(|v| v != "0").unwrap_or(true);
            assert_eq!(this.autocorrect, want, "表と違う既定になっている");
        });
    }
}

#[cfg(test)]
mod docx_formula_tests {
    use crate::*;

    /// **docx には値を焼く**(2026-08-20 発注者。DESIGN「エンジンの統一」3段目)。
    ///
    /// 前は `=SUM(B2:B4)` の字がそのまま docx に出ていた。Word で開いた相手には
    /// **答えでなく式が見える**。画面・HTML・紙は写しの値を見せているので、
    /// docx だけが素通しでずれていた。
    ///
    /// 確かめ方はメモのとおり2つ — docx 側が値であること、`.adoc` の正本は
    /// 式のままであること。
    #[gpui::test]
    fn a_formula_shows_its_value_while_the_source_stays_a_formula(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            // 2 と 3 の表に =SUM(A1:B1)
            let cell = |x: &str| typeset::Cellbox {
                paragraphs: Document::plain(x).paragraphs().cloned().collect(),
                ..Default::default()
            };
            this.doc.blocks.push(typeset::Block::Table(typeset::Table {
                rows: vec![vec![cell("2"), cell("3"), cell("=SUM(A1:B1)")]],
                ..Default::default()
            }));

            let out = this.doc_for_save(None);
            let text = |d: &typeset::Document| -> Vec<String> {
                d.blocks
                    .iter()
                    .filter_map(|b| match b {
                        typeset::Block::Table(t) => Some(t.clone()),
                        _ => None,
                    })
                    .flat_map(|t| {
                        t.rows
                            .into_iter()
                            .flatten()
                            .map(|c| typeset::paras_text(&c.paragraphs))
                            .collect::<Vec<_>>()
                    })
                    .collect()
            };
            // docx へ出す写しは**値**
            assert!(text(&out).contains(&"5".to_string()), "docx に値が焼けていない: {:?}", text(&out));
            // **正本は式のまま**(開き直せばまた計算される)
            assert!(
                text(&this.doc).iter().any(|x| x.starts_with("=SUM")),
                "正本の式が消えた: {:?}",
                text(&this.doc)
            );
        });
    }

    /// 式が無ければ写しも作らない(倹約)。触っていないことを字で見る
    #[gpui::test]
    fn no_formula_means_the_table_is_left_alone(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let cell = |x: &str| typeset::Cellbox {
                paragraphs: Document::plain(x).paragraphs().cloned().collect(),
                ..Default::default()
            };
            this.doc.blocks.push(typeset::Block::Table(typeset::Table {
                rows: vec![vec![cell("りんご"), cell("100")]],
                ..Default::default()
            }));
            assert!(!ops::table::has_formula(&this.doc), "式が無いのに有ると言う");
            let out = this.doc_for_save(None);
            let present = out.blocks.iter().any(|b| matches!(b, typeset::Block::Table(_)));
            assert!(present, "表が消えた");
        });
    }
    #[gpui::test]
    /// **表は行数と列数を打ってから挿します**(2026-08-25 発注者
    /// 「行×列を選ぶ画面は、数値入力にしないと選択ではだめでしょう」)。
    ///
    /// 前は 64 個の組を一覧に並べていました。4×6 を出すのに 64 個から
    /// 目で探すことになり、使えませんでした。
    fn a_table_is_inserted_by_typing_rows_and_columns(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            // 押すと欄が出るだけ。**まだ表は入りません**
            this.run_cmd("instable", cx);
            assert!(this.tbl_open, "打つ欄が出ていません");
            assert!(!this.doc.blocks.iter().any(|b| matches!(b, typeset::Block::Table(_))),
                    "押しただけで表が入っています");
            // 2行5列と打つ
            this.tbl_ed = Editor::new("2,5");
            this.tbl_commit(cx);
            let t = this.doc.blocks.iter().find_map(|b| match b {
                typeset::Block::Table(t) => Some(t),
                _ => None,
            }).expect("表が入っていません");
            assert_eq!(t.rows.len(), 2, "行の数が打ったとおりではありません");
            assert_eq!(t.rows[0].len(), 5, "列の数が打ったとおりではありません");
            assert!(!this.tbl_open, "挿した後も欄が開いたままです");
            // **横幅は文章の幅。** 列の指定を持たないので、組む側が行長を割ります
            // The widths are written (w:tcW, w:gridCol): the width of the text divided by the columns
            assert_eq!(t.col_mm.len(), 5, "the column widths are not set");
            assert!((t.col_mm.iter().sum::<f32>() - this.pg.measure_mm()).abs() < 0.1);

            // `3x4` や `3 4` も同じに読みます — 打ち方で断らないため
            for type_in in ["3x4", "3 4", "3、4"] {
                this.tbl_ed = Editor::new(type_in);
                this.tbl_open = true;
                this.tbl_commit(cx);
                assert!(!this.tbl_open, "「{type_in}」が読めていません");
            }
            // **数が読めなければ断ります。** 黙って 3×3 を入れません
            let before = this.doc.blocks.len();
            this.tbl_ed = Editor::new("あ");
            this.tbl_open = true;
            this.tbl_commit(cx);
            assert!(this.tbl_open, "読めない字を受け付けています");
            assert_eq!(this.doc.blocks.len(), before, "読めないのに表が入りました");
            // **大きすぎるものも断ります**(打ち間違いで固まらないように)
            this.tbl_ed = Editor::new("999,999");
            this.tbl_commit(cx);
            assert!(this.tbl_open, "大きすぎる数を受け付けています");
        });
    }

    #[gpui::test]
    /// **日付は形式の一覧から選びます**(2026-08-25 発注者「形式の一覧は必要」)。
    ///
    /// 前は西暦の1つだけを固定で挿していました。事務の様式は和暦で書く
    /// ものが多く、毎回打ち直すことになっていました。
    /// **自動更新は作りません** — 入るのは固定の字です。
    fn a_date_is_inserted_in_the_chosen_format(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.run_cmd("datetime", cx);
            assert_eq!(this.open_list, Some("datetime"), "一覧が開いていません");
            let shape = this.list_items("datetime");
            assert!(shape.len() >= 5, "形が {} 個しかありません", shape.len());
            // 西暦と和暦が両方あること
            assert!(shape.iter().any(|(k, _)| k.contains("年") && k.contains("月")),
                    "西暦の形がありません: {shape:?}");
            assert!(shape.iter().any(|(k, _)| k.starts_with("令和") || k.starts_with("平成")),
                    "和暦の形がありません: {shape:?}");
            // 選ぶと本文に固定の字で入る
            let choose = shape[0].0.clone();
            this.choose_list("datetime", &choose, cx);
            assert!(this.ed.text().contains(&choose), "選んだ形が入っていません");
            assert_eq!(this.open_list, None, "選んだ後も一覧が開いたままです");
        });
    }

    /// 和暦の境目。**改元の日から新しい元号**になります
    #[test]
    fn the_japanese_era_changes_on_the_era_start_date() {
        use crate::cmds::wareki;
        assert_eq!(wareki(2026, 8, 25), Some(("令和", "R", 8)));
        assert_eq!(wareki(2019, 5, 1), Some(("令和", "R", 1)), "改元の当日は令和");
        assert_eq!(wareki(2019, 4, 30), Some(("平成", "H", 31)), "改元の前日は平成");
        assert_eq!(wareki(1989, 1, 8), Some(("平成", "H", 1)));
        assert_eq!(wareki(1989, 1, 7), Some(("昭和", "S", 64)), "改元の前日は昭和");
        assert_eq!(wareki(1900, 1, 1), None, "昭和より前は元号を出しません");
    }

    #[gpui::test]
    /// **フォルダを開くと、一覧にフォルダの中身が出ます**
    /// (手引き `docs/ja/commands/ファイル/フォルダーを開く.adoc`)。
    ///
    /// 2026-08-25 発注者「どうしてフォルダーを開くがないのだ」。
    /// 前は起動のときにしか選べず、動かしている間は替えられませんでした。
    fn open_folder_shows_list(cx: &mut gpui::TestAppContext) {
        // The open folder of Python is one global shared by the tests that run side by side:
        // hold the same lock as the macros dialog tests, and put it back
        let _g = crate::macro_tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            // ファイルのページに口があること
            let ids: Vec<&str> = this.file_menu().iter().map(|i| i.id).collect();
            assert!(ids.contains(&"f-folder"), "ファイルのページに口がありません");
            let d = std::env::temp_dir();
            this.show_folder(d.clone());
            assert!(this.rp_open, "一覧が開いていません");
            assert_eq!(this.rp_tab, 3, "フォルダの中身の面になっていません");
            // **綴りの .venv を Python の第一候補にします**
            assert_eq!(pyrun::work_dir(), Some(d), "綴りが Python に伝わっていません");
        });
        pyrun::set_work_dir(None);
    }

    #[gpui::test]
    /// **エクスポートは形を選んでから出します**
    /// (手引き `docs/ja/commands/ファイル/名前を付けてダウンロード.adoc`)。
    ///
    /// 前は「印刷」と「Web の形で書き出す」に分かれていて、
    /// どこから何が出せるのかが探しにくい形でした。
    fn export_picks_shape(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let ids: Vec<&str> = this.file_menu().iter().map(|i| i.id).collect();
            assert!(ids.contains(&"f-export"), "ファイルのページに口がありません");
            // **ファイルのページのボタンは `file_menu_click`** を通ります
            this.file_menu_click("f-export", cx);
            assert_eq!(this.file_view, 7, "the tiles of Download as are not open");
            let shape: Vec<String> =
                this.list_items("f-export").into_iter().map(|(k, _)| k).collect();
            // **文章の節から出せるのは7つ**(手引きの表。テンプレートの形は Euro-Office と同じ名前)
            assert_eq!(shape, vec!["docx", "dotx", "ott", "html", "pdf", "md", "text"], "出せる形が表と違います");
            // **`.adoc` は出しません** — 保存の側だからです
            assert!(!shape.iter().any(|k| k == "adoc"), "adoc が書き出しに出ています");
        });
    }


}

#[cfg(test)]
mod doc_shape_tests {
    use crate::*;

    fn box_h(page: usize, x: f32, y: f32) -> typeset::DocShape {
        typeset::DocShape {
            page,
            x_mm: x,
            y_mm: y,
            w_mm: 40.0,
            h_mm: 25.0,
            look: book::SheetShape {
                kind: "rect".into(),
                fill: Some("DDE7F0".into()),
                line: Some("2E5A87".into()),
                line_w: 1.5,
                alpha: 1.0,
                ..Default::default()
            },
            z: 0, boxed: None }
    }

    /// **文書の図形が、リボンのレイアウトの札で動く。**
    ///
    /// 2026-08-30。それまで文書は図形を画面に出せず、5つの札が灰色でした。
    #[gpui::test]
    fn the_layout_tab_moves_document_shapes(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.doc.shapes = vec![box_h(0, 25.0, 60.0), box_h(0, 80.0, 60.0)];
        });
        // 重なり順は並び。前面へ移動で入れ替わる
        w.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.run_cmd("img-movefrwd", cx);
            assert_eq!(this.doc.shapes[1].x_mm, 25.0, "並びが変わっていない");
            assert_eq!(this.shape_sel, Some(1), "選びが付いてきていない");
        });
        // 束ねる → 解く
        w.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.run_cmd("img-group", cx);
            let g = this.doc.shapes[0].look.group;
            assert_ne!(g, 0, "束ねていない");
            assert_eq!(this.doc.shapes[1].look.group, g, "番号が揃っていない");
            this.run_cmd("img-group", cx);
            assert_eq!(this.doc.shapes[0].look.group, 0, "解けていない");
        });
        // 配置は一覧から揃え方を選ぶ(左・中央・右・上・中・下)
        w.update(cx, |this, cx| {
            this.shape_sel = Some(0);
            this.run_cmd("img-align", cx);
            assert_eq!(this.open_list, Some("img-align"), "揃え方の一覧が開かない");
            assert_eq!(this.list_items("img-align").len(), 6, "揃え方は6つ");
            this.choose_list("img-align", "left", cx);
            assert_eq!(this.open_list, None, "選んだのに一覧が閉じない");
            assert_eq!(this.doc.shapes[0].x_mm, this.doc.shapes[1].x_mm, "左でそろっていない");
            this.doc.shapes[1].x_mm = 80.0;
            this.run_cmd("img-align", cx);
            this.choose_list("img-align", "right", cx);
            let r0 = this.doc.shapes[0].x_mm + this.doc.shapes[0].w_mm;
            let r1 = this.doc.shapes[1].x_mm + this.doc.shapes[1].w_mm;
            assert!((r0 - r1).abs() < 0.01, "右でそろっていない: {r0} {r1}");
            this.doc.shapes[1].y_mm = 100.0;
            this.run_cmd("img-align", cx);
            this.choose_list("img-align", "bottom", cx);
            let b0 = this.doc.shapes[0].y_mm + this.doc.shapes[0].h_mm;
            let b1 = this.doc.shapes[1].y_mm + this.doc.shapes[1].h_mm;
            assert!((b0 - b1).abs() < 0.01, "下でそろっていない: {b0} {b1}");
        });
        // 図形を選んでいなければ、理由を言って断る
        w.update(cx, |this, cx| {
            this.shape_sel = None;
            this.status = "".into();
            this.run_cmd("img-movefrwd", cx);
            assert!(!this.status.is_empty(), "図形なしで押して何も言わない");
        });
    }

    /// **図形をつまんで動かすと、その場所に留まる。**
    #[gpui::test]
    fn dragging_a_shape_moves_it(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.doc.shapes = vec![box_h(0, 25.0, 60.0)];
            // 掴んだ所と図形の位置を控える(クリックが立てるのと同じ形)
            this.shape_drag = Some((0, (30.0, 65.0), (25.0, 60.0)));
            this.shape_move(50.0, 85.0);
            assert!((this.doc.shapes[0].x_mm - 45.0).abs() < 0.01, "x: {}", this.doc.shapes[0].x_mm);
            assert!((this.doc.shapes[0].y_mm - 80.0).abs() < 0.01, "y: {}", this.doc.shapes[0].y_mm);
            assert!(this.dirty, "動かしたのに変更の印が立っていない");
        });
    }

    /// A shape that is dragged to another place is saved in an odt at the new place
    #[gpui::test]
    fn a_dragged_shape_is_saved_in_an_odt_where_it_was_dropped(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("writer-odt-drag-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            this.open_odt(&dir.join("contextual-off-neighbour.odt"), include_bytes!("../../odt/testdata/contextual-off-neighbour.odt").to_vec());
            this.release_lock();
            this.view_only = false;
            this.native = false;
            this.doc.shapes = vec![box_h(0, 25.0, 60.0)];
            this.shape_drag = Some((0, (30.0, 65.0), (25.0, 60.0)));
            this.shape_move(50.0, 85.0);
            let to = dir.join("out.odt");
            this.save_odt(to.clone());
            let mut z = zip::ZipArchive::new(std::fs::File::open(&to).expect("saved")).expect("zip");
            let mut c = String::new();
            std::io::Read::read_to_string(&mut z.by_name("content.xml").expect("content"), &mut c).expect("text");
            let _ = std::fs::remove_dir_all(&dir);
            assert!(c.contains("<draw:custom-shape") && c.contains(r#"svg:x="45mm""#) && c.contains(r#"svg:y="80mm""#), "{c}");
            assert!(this.notes.is_empty(), "{:?}", this.notes);
        });
    }

    /// An anchor of a shape of a docx (not one of ours: the name does not start with `joshape`),
    /// `x` from the page and `y` from its paragraph
    fn docx_box(x: f32, y: f32, w: f32, h: f32) -> String {
        let sp = typeset::DocShape {
            page: 0,
            x_mm: x,
            y_mm: y,
            w_mm: w,
            h_mm: h,
            look: book::SheetShape { kind: "rect".into(), fill: Some("99CCFF".into()), line: Some("0000FF".into()), ..Default::default() },
            z: 0, boxed: None };
        ooxml::shape_anchor_run(&sp, 7)
            .replace("joshape7p0", "box7")
            .replace(r#"<wp:positionV relativeFrom="page">"#, r#"<wp:positionV relativeFrom="paragraph">"#)
    }

    /// A writer with three paragraphs and a drawing on the first, laid out
    fn with_drawing(this: &mut Writer) -> (f32, f32) {
        let mut d = Document::plain("one\ntwo\nthree\nfour\nfive");
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(docx_box(60.0, 5.0, 30.0, 20.0));
        }
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.lay();
        let b = this.drawing_boxes.first().cloned().expect("the drawing has a box");
        let r = this.drawing_rect(&b);
        // the middle of it, in px of the edit area
        let pxmm = PX_PER_MM * this.zoom;
        ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - this.scroll_mm) * pxmm + 14.0)
    }

    /// A writer with a drawing behind the text on the first paragraph (`x` from the page, `y`
    /// from the paragraph), laid out; the px of a point of the edit area for the page point
    /// (`ax`, `ay` from the drawing's top left, mm)
    fn with_behind(this: &mut Writer, x: f32, y: f32, ax: f32, ay: f32) -> (f32, f32) {
        let mut d = Document::plain("one\ntwo\nthree\nfour\nfive");
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(docx_box(x, y, 30.0, 20.0).replace(r#"behindDoc="0""#, r#"behindDoc="1""#));
        }
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.lay();
        let b = this.drawing_boxes.first().cloned().expect("the drawing has a box");
        assert!(b.behind);
        let r = this.drawing_rect(&b);
        let pxmm = PX_PER_MM * this.zoom;
        ((r[0] + ax) * pxmm + 28.0, (r[1] + ay - this.scroll_mm) * pxmm + 14.0)
    }

    /// A drawing behind the text is picked when the pointer is not on a letter and nothing in
    /// front is hit, as Euro-Office does; on a letter the press is the text's
    #[gpui::test]
    fn a_drawing_behind_the_text_is_picked_off_the_letters(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let left = this.pg.left_mm;
            // the drawing stands over the first lines of text, from the left margin
            let (px, py) = with_behind(this, left, 0.0, 25.0, 3.0);
            this.click_at_ctrl(px, py, false, false);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Anchor, 0)), "off the letters it is picked");
            this.draw_drag = None;
            this.draw_sel = None;
            // on the letters of the first line: the text takes the press
            let (px, py) = with_behind(this, left, 0.0, 2.0, 3.0);
            let on_text = this.point_in_text((px - 28.0) / (PX_PER_MM * this.zoom) - this.left_at(0.0), (py - 14.0) / (PX_PER_MM * this.zoom) + this.scroll_mm);
            assert!(on_text, "the point should be on a letter of the line");
            this.click_at_ctrl(px, py, false, false);
            assert_eq!(this.draw_sel, None, "on a letter the text takes it");
        });
    }

    /// A writer with two lines of text and a picture in the line of the first, laid out; the
    /// middle of the picture in px of the edit area
    fn with_inline_picture(this: &mut Writer) -> (f32, f32) {
        let mut d = Document::plain("one two three\nfour five six\nseven");
        let pic = r#"<w:r><w:drawing><wp:inline><wp:extent cx="1440000" cy="720000"/><wp:docPr id="1" name="p"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rId1"/></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1440000" cy="720000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#;
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(pic.to_string());
            p.images.push(typeset::InlineImage { shape: None, bytes: std::sync::Arc::new(tiny_png()), w_mm: 40.0, h_mm: 20.0, tex: None, src: None, off: 4, fill: None, parts: Vec::new(), valign: Default::default() });
        }
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.lay();
        let b = this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Inline).cloned().expect("the picture has a box");
        let r = this.drawing_rect(&b);
        let pxmm = PX_PER_MM * this.zoom;
        ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - this.scroll_mm) * pxmm + 14.0)
    }

    /// A one pixel PNG
    fn tiny_png() -> Vec<u8> {
        vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D,
            0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xFF, 0xFF, 0x3F, 0, 0x05, 0xFE, 0x02, 0xFE, 0xA7, 0x35, 0x81, 0x84, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ]
    }

    /// The dimming rule: what Euro-Office dims while a picture is selected is dimmed here, the
    /// shading and the text controls stay, and the ordering buttons need a shape
    #[gpui::test]
    fn a_selected_picture_dims_what_euro_office_dims(cx: &mut gpui::TestAppContext) {
        use crate::{selection_allows, SelKind};
        // The pure rule
        for id in ["linespace", "borders", "dropcap", "instable", "pagebreak", "blankpage", "datetime", "insequation", "inssymbol", "columns", "co-addcomment", "lay-spin"] {
            assert!(selection_allows(id, SelKind::Text), "{id} on text");
            assert!(!selection_allows(id, SelKind::Picture), "{id} on a picture");
        }
        for id in ["paracolor", "bold", "linenumbers", "hyphenation"] {
            assert!(selection_allows(id, SelKind::Picture), "{id} stays on a picture");
        }
        for id in ["img-movefrwd", "img-movebkwd", "img-align", "img-group", "shapes-merge"] {
            assert!(!selection_allows(id, SelKind::Text), "{id} on text");
            assert!(!selection_allows(id, SelKind::Picture), "{id} on an inline picture");
            assert!(selection_allows(id, SelKind::Shape), "{id} on a shape");
        }
        // Through the writer, with a picked picture
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (px, py) = with_inline_picture(this);
            assert!(this.can_press("linespace") && !this.can_press("img-align"), "text selected");
            this.click_at_ctrl(px, py, false, false);
            this.draw_drag = None;
            assert_eq!(this.selection_kind(), SelKind::Picture);
            for id in ["linespace", "borders", "co-addcomment", "columns", "img-movefrwd", "img-group"] {
                assert!(!this.can_press(id), "{id} should be dimmed");
            }
            assert!(this.can_press("paracolor"), "shading stays");
        });
    }

    /// The Wrapping list turns a picture in the line into a floating one that stays where it is on
    /// the page, and back into the line; each is one step of undo (Euro-Office, ECMA-376 20.4.2.8,
    /// 20.4.2.3)
    #[gpui::test]
    fn the_wrapping_list_takes_a_picture_out_of_the_line_and_back(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (px, py) = with_inline_picture(this);
            this.click_at_ctrl(px, py, false, false);
            this.draw_drag = None;
            assert_eq!(this.wrap_now(), Some("inline"));
            // the list has the entry of the picture's style checked, "In line with text" for a
            // picture in the line
            let mut items = this.wrap_items();
            assert_eq!(this.layout_list_marks("img-wrapping", &mut items).0, vec!["inline".to_string()]);
            let b = this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Inline).cloned().expect("box");
            let before = this.drawing_rect(&b);
            let steps = this.undo_stack.len();
            let pic_before = this.doc.inline_drawings()[0].clone();
            this.wrap_choose("square");
            assert_eq!(this.undo_stack.len(), steps + 1, "one step: {}", this.status);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Anchor, 0)));
            assert_eq!(this.wrap_now(), Some("square"));
            assert_eq!(this.layout_list_marks("img-wrapping", &mut items).0, vec!["square".to_string()]);
            assert!(this.doc.inline_drawings().is_empty());
            let a = this.doc.drawing_anchors()[0].clone();
            assert!(a.contains("<wp:anchor") && a.contains(r#"<wp:docPr id="1" name="p"/>"#) && a.contains(r#"<wp:extent cx="1440000" cy="720000"/>"#), "{a}");
            // it stands where the picture stood (the text went round it)
            let nb = this.box_of((paper::BoxKind::Anchor, 0)).cloned().expect("the floating picture has a box");
            let now = this.drawing_rect(&nb);
            assert!((now[0] - before[0]).abs() < 0.3 && (now[1] - before[1]).abs() < 0.3, "{now:?} / {before:?}");
            assert!((now[2] - before[2]).abs() < 0.01 && (now[3] - before[3]).abs() < 0.01);
            // and into the line again: the same picture at the same byte
            this.wrap_choose("inline");
            assert_eq!(this.undo_stack.len(), steps + 2);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Inline, 0)));
            let back = this.doc.inline_drawings()[0].clone();
            assert_eq!((back.off, back.w_mm, back.h_mm), (pic_before.off, pic_before.w_mm, pic_before.h_mm));
            assert!(this.doc.drawings().is_empty());
            // one Undo each
            this.undo_step();
            assert_eq!((this.doc.drawings().len(), this.doc.inline_drawings().len()), (1, 0));
            this.undo_step();
            assert_eq!((this.doc.drawings().len(), this.doc.inline_drawings().len()), (0, 1));
            assert_eq!(this.doc.inline_drawings()[0].off, pic_before.off);
            // the file written from it has the drawing as it was
            let xml = ooxml::write_document_xml(&this.doc_for_save(None));
            assert!(xml.contains("<wp:inline") && !xml.contains("<wp:anchor"), "{xml}");
        });
    }

    /// A picture in the line is picked, carried to a place in the text, resized (a corner keeps
    /// the proportions), deleted; each is one step of undo
    #[gpui::test]
    fn a_picture_in_the_line_is_picked_carried_resized_and_deleted(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (px, py) = with_inline_picture(this);
            let pxmm = PX_PER_MM * this.zoom;
            let steps = this.undo_stack.len();
            // picked by a press
            this.click_at_ctrl(px, py, false, false);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Inline, 0)));
            this.draw_drag = None;
            // a corner pulled keeps the proportions of a picture (2:1)
            let b = this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Inline).cloned().expect("box");
            let r = this.drawing_rect(&b);
            let (hx, hy) = ((r[0] + r[2]) * pxmm + 28.0, (r[1] + r[3] - this.scroll_mm) * pxmm + 14.0);
            this.drag_for_check((hx, hy), (hx + 20.0 * pxmm, hy + 3.0 * pxmm));
            let i = this.doc.inline_drawings()[0].clone();
            assert!((i.w_mm - 60.0).abs() < 0.3 && (i.w_mm / i.h_mm - 2.0).abs() < 0.02, "{i:?}");
            assert_eq!(this.undo_stack.len(), steps + 1, "one pull is one step");
            // carried to a letter of the second line: it stands there, as a character
            let b = this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Inline).cloned().expect("box");
            let r = this.drawing_rect(&b);
            let (cx0, cy0) = ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - this.scroll_mm) * pxmm + 14.0);
            let line = this.page.lines.iter().filter(|l| l.from_body).nth(1).expect("second line").clone();
            let target = &line.body_cells()[5];
            let (tx, ty) = ((this.left_at(line.y_mm) + target.x_mm + 0.5) * pxmm + 28.0, (line.y_mm - this.scroll_mm - 1.0) * pxmm + 14.0);
            let steps = this.undo_stack.len();
            this.drag_for_check((cx0, cy0), (tx, ty));
            assert_eq!(this.doc.inline_home(0), Some(1));
            assert_eq!(this.doc.inline_drawings()[0].off, 5, "before the sixth byte of its new paragraph");
            assert_eq!(this.undo_stack.len(), steps + 1);
            // and the Delete key removes it; undo brings it back
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Inline, 0)));
            assert!(this.drawing_delete_selected());
            assert!(this.doc.inline_drawings().is_empty());
            this.undo_step();
            assert_eq!(this.doc.inline_drawings().len(), 1);
        });
    }

    /// A picture in a cell of a table is carried into another cell, and out of the table into
    /// the body, as a character at the place where it is let go
    #[gpui::test]
    fn a_picture_in_a_cell_is_dropped_into_another_cell(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let cell = |s: &str| typeset::Cellbox {
                paragraphs: Document::plain(s).paragraphs().cloned().collect(),
                ..Default::default()
            };
            let mut d = Document::plain("body text");
            let mut c0 = cell("alpha beta");
            c0.paragraphs[0].images.push(typeset::InlineImage { shape: None, bytes: std::sync::Arc::new(tiny_png()), w_mm: 20.0, h_mm: 10.0, tex: None, src: None, off: 5, fill: None, parts: Vec::new(), valign: Default::default() });
            d.blocks.push(typeset::Block::Table(typeset::Table { rows: vec![vec![c0, cell("gamma delta")]], ..Default::default() }));
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            let pxmm = PX_PER_MM * this.zoom;
            let centre = |t: &Writer| {
                let b = t.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Inline).cloned().expect("the picture has a box");
                let r = t.drawing_rect(&b);
                ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - t.scroll_mm) * pxmm + 14.0)
            };
            // picked and carried to the letters of the other cell: "gamma" | " delta" (after "gamma ")
            let (px, py) = centre(this);
            let line = this.page.lines.iter().find(|l| l.cell == Some((0, 0, 1))).expect("the other cell's line").clone();
            let target = &line.body_cells()[6];
            let (tx, ty) = ((this.left_at(line.y_mm) + target.x_mm + 0.5) * pxmm + 28.0, (line.y_mm - this.scroll_mm - 1.0) * pxmm + 14.0);
            let steps = this.undo_stack.len();
            this.drag_for_check((px, py), (tx, ty));
            let typeset::Block::Table(t) = &this.doc.blocks[1] else { panic!("table") };
            assert!(t.rows[0][0].paragraphs[0].images.is_empty(), "it left its cell");
            let im = &t.rows[0][1].paragraphs[0].images;
            assert_eq!(im.len(), 1);
            assert_eq!(im[0].off, 6, "before the seventh byte of the other cell");
            assert_eq!(this.undo_stack.len(), steps + 1, "one drag is one step");
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Inline, 0)));
            // and out of the table, to a letter of the paragraph above it
            let (px, py) = centre(this);
            let line = this.page.lines.iter().find(|l| l.from_body).expect("the body line").clone();
            let target = &line.body_cells()[3];
            let (tx, ty) = ((this.left_at(line.y_mm) + target.x_mm + 0.5) * pxmm + 28.0, (line.y_mm - this.scroll_mm - 1.0) * pxmm + 14.0);
            this.drag_for_check((px, py), (tx, ty));
            assert_eq!(this.doc.inline_home(0), Some(0));
            assert_eq!(this.doc.inline_drawings()[0].off, 3);
            this.undo_step();
            let typeset::Block::Table(t) = &this.doc.blocks[1] else { panic!("table") };
            assert_eq!(t.rows[0][1].paragraphs[0].images.len(), 1, "undone: back in the cell");
        });
    }

    /// A group of two shapes on the first paragraph, 60 x 30mm at 50mm from the left of the page
    fn with_group(this: &mut Writer) {
        let group = r#"<w:r><w:drawing><wp:anchor behindDoc="0"><wp:positionH relativeFrom="page"><wp:posOffset>1800000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="2160000" cy="1080000"/><wp:wrapNone/><wp:docPr id="1" name="g"/><a:graphic><a:graphicData><wpg:wgp><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2160000" cy="1080000"/><a:chOff x="0" y="0"/><a:chExt cx="2160000" cy="1080000"/></a:xfrm></wpg:grpSpPr><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="720000" cy="720000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="1080000" y="360000"/><a:ext cx="720000" cy="720000"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp></wpg:wgp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#;
        let mut d = Document::plain("one\ntwo\nthree\nfour\nfive");
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(group.to_string());
        }
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.lay();
    }

    /// The first press on a group picks the group; a second press on one of its shapes picks
    /// the shape, which is then moved and resized inside the group; one action is one undo step
    #[gpui::test]
    fn a_shape_of_a_group_is_picked_by_a_second_press(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            with_group(this);
            let pxmm = PX_PER_MM * this.zoom;
            let g = this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Anchor).cloned().expect("group box");
            let kid = this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Child(1)).cloned().expect("child box");
            let px_of = |this: &Writer, b: &paper::DrawingBox| {
                let r = this.drawing_rect(b);
                ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - this.scroll_mm) * pxmm + 14.0)
            };
            let (kx, ky) = px_of(this, &kid);
            // the first press picks the group, not its shape
            this.click_at_ctrl(kx, ky, false, false);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Anchor, 0)), "{g:?}");
            this.draw_drag = None;
            // the second press picks the shape under it
            this.click_at_ctrl(kx, ky, false, false);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Child(1), 0)));
            this.draw_drag = None;
            // carried 10mm to the left and 2mm down: only that shape changes
            let before = typeset::group_children(&this.doc.drawing_anchors()[0]);
            let steps = this.undo_stack.len();
            this.drag_for_check((kx, ky), (kx - 10.0 * pxmm, ky + 2.0 * pxmm));
            let after = typeset::group_children(&this.doc.drawing_anchors()[0]);
            assert_eq!(after[0], before[0]);
            assert!((after[1].dx_mm - before[1].dx_mm + 10.0).abs() < 0.3 && (after[1].dy_mm - before[1].dy_mm - 2.0).abs() < 0.3, "{before:?} {after:?}");
            assert_eq!(this.undo_stack.len(), steps + 1);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Child(1), 0)));
            // the bottom right handle makes it 5mm wider
            let r = this.drawing_rect(&this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Child(1)).cloned().expect("child"));
            let (hx, hy) = ((r[0] + r[2]) * pxmm + 28.0, (r[1] + r[3] - this.scroll_mm) * pxmm + 14.0);
            this.drag_for_check((hx, hy), (hx + 5.0 * pxmm, hy));
            let wider = typeset::group_children(&this.doc.drawing_anchors()[0]);
            assert!((wider[1].w_mm - after[1].w_mm - 5.0).abs() < 0.3, "{after:?} {wider:?}");
            // Delete removes the shape, not the group; undo brings it back
            assert!(this.drawing_delete_selected());
            assert_eq!(typeset::group_children(&this.doc.drawing_anchors()[0]).len(), 1);
            this.undo_step();
            assert_eq!(typeset::group_children(&this.doc.drawing_anchors()[0]).len(), 2);
        });
    }

    /// A drawing of the header is picked, carried and resized only while the header is being
    /// edited, on the page it is on; every page shows the change
    #[gpui::test]
    fn a_drawing_of_the_header_is_picked_only_while_the_header_is_edited(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = Document::plain("one\ntwo\nthree");
            d.header.anchors.push(docx_box(60.0, 5.0, 30.0, 10.0).replace(r#"relativeFrom="paragraph""#, r#"relativeFrom="page""#));
            // (as a file is read: the part's paragraph holds the anchor, and the part holds a copy)
            let mut hp = typeset::Paragraph::default();
            hp.anchors.push(d.header.anchors[0].clone());
            d.header.paragraphs = vec![hp];
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            let pxmm = PX_PER_MM * this.zoom;
            // not being edited: no box, a press is the text's
            assert!(!this.drawing_boxes.iter().any(|b| matches!(b.kind, paper::BoxKind::HeadFoot(..))));
            this.open_hf(false);
            let b = this.drawing_boxes.iter().find(|b| matches!(b.kind, paper::BoxKind::HeadFoot(false, 0))).cloned().expect("a box of the header on the first page");
            let r = this.drawing_rect(&b);
            let (px, py) = ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - this.scroll_mm) * pxmm + 14.0);
            this.click_at_ctrl(px, py, false, false);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::HeadFoot(false, 0), 0)));
            this.draw_drag = None;
            let before = typeset::drawing_info(&this.doc.header.anchors[0]).expect("info");
            let steps = this.undo_stack.len();
            this.drag_for_check((px, py), (px + 10.0 * pxmm, py + 4.0 * pxmm));
            let after = typeset::drawing_info(&this.doc.header.anchors[0]).expect("info");
            assert!((after.x_mm - before.x_mm - 10.0).abs() < 0.3 && (after.y_mm - before.y_mm - 4.0).abs() < 0.3, "{before:?} {after:?}");
            assert_eq!(this.undo_stack.len(), steps + 1);
            // the paragraph of the part, which a docx is written from, holds the new place
            assert_eq!(this.doc.header.paragraphs[0].anchors[0], this.doc.header.anchors[0]);
            // the panel closed: the press is not the drawing's
            this.hf_edit = None;
            this.refresh_hf_boxes();
            this.click_at_ctrl(px + 10.0 * pxmm, py + 4.0 * pxmm, false, false);
            assert_eq!(this.draw_sel, None);
        });
    }

    /// A group of an odt (one anchor for each shape): the first press picks the group, which moves
    /// and is deleted as one; a second press on a shape picks that shape alone
    #[gpui::test]
    fn a_group_of_an_odt_is_picked_whole_and_then_by_its_shape(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb"><office:automatic-styles><style:style style:name="sh" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff0000" style:wrap="run-through" style:horizontal-pos="from-left" style:horizontal-rel="paragraph" style:vertical-pos="from-top" style:vertical-rel="paragraph"/></style:style></office:automatic-styles><office:body><office:text><text:p>one</text:p><text:p>two<draw:g text:anchor-type="paragraph" draw:name="G"><draw:custom-shape draw:name="a" draw:style-name="sh" svg:x="30mm" svg:y="10mm" svg:width="20mm" svg:height="20mm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:custom-shape draw:name="b" draw:style-name="sh" svg:x="70mm" svg:y="10mm" svg:width="20mm" svg:height="20mm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></draw:g></text:p><text:p>three</text:p></office:text></office:body></office:document-content>"##;
            let (d, _) = odt::parse(content, "<office:document-styles/>", "");
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            assert_eq!(this.doc.drawings().len(), 2);
            let pxmm = PX_PER_MM * this.zoom;
            let centre = |t: &Writer, i: usize| {
                let b = t.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Anchor && b.index == i).cloned().expect("box");
                let r = t.drawing_rect(&b);
                ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - t.scroll_mm) * pxmm + 14.0)
            };
            // the first press on the second shape picks the group
            let (bx, by) = centre(this, 1);
            this.click_at_ctrl(bx, by, false, false);
            assert_eq!(this.draw_grp, vec![0, 1]);
            let sel = this.selection_box().expect("selection box");
            let (a, b) = (this.drawing_boxes[0].clone(), this.drawing_boxes[1].clone());
            assert!((sel.x_mm - a.x_mm).abs() < 0.01 && (sel.x_mm + sel.w_mm - (b.x_mm + b.w_mm)).abs() < 0.01, "{sel:?} {a:?} {b:?}");
            // a press and a drag in one motion moves both, in one step of undo
            this.draw_drag = None;
            this.draw_sel = None;
            this.draw_grp.clear();
            // (a shape may take another paragraph's anchor when it is carried, so the places are
            // compared on the page)
            let rects = |t: &Writer| -> Vec<[f32; 4]> {
                (0..2).map(|i| t.drawing_rect(&t.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Anchor && b.index == i).cloned().expect("box"))).collect()
            };
            let before = rects(this);
            let steps = this.undo_stack.len();
            this.drag_for_check((bx, by), (bx + 10.0 * pxmm, by + 4.0 * pxmm));
            let after = rects(this);
            for i in 0..2 {
                assert!((after[i][0] - before[i][0] - 10.0).abs() < 0.3 && (after[i][1] - before[i][1] - 4.0).abs() < 0.3, "{i}: {:?} {:?}", before[i], after[i]);
            }
            assert_eq!(this.undo_stack.len(), steps + 1);
            assert_eq!(this.draw_grp, vec![0, 1]);
            // a second press on a shape picks that shape alone
            let (bx, by) = centre(this, 1);
            this.click_at_ctrl(bx, by, false, false);
            assert!(this.draw_grp.is_empty());
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Anchor, 1)));
            this.draw_drag = None;
            // moved alone: the other stays
            let before = rects(this);
            this.drag_for_check((bx, by), (bx - 6.0 * pxmm, by));
            let after = rects(this);
            assert!((after[1][0] - before[1][0] + 6.0).abs() < 0.3 && (after[0][0] - before[0][0]).abs() < 0.01, "{before:?} {after:?}");
            // pressed off every shape and on the first again: the group; Delete takes it whole
            this.draw_sel = None;
            let (ax, ay) = centre(this, 0);
            this.click_at_ctrl(ax, ay, false, false);
            assert_eq!(this.draw_grp, vec![0, 1]);
            this.draw_drag = None;
            assert!(this.drawing_delete_selected());
            assert_eq!(this.doc.drawings().len(), 0);
            assert!(this.draw_grp.is_empty());
        });
    }

    /// A group of an odt carried onto another paragraph: its shapes leave their paragraph
    /// together and join that one, in one step of undo, and stay a group
    #[gpui::test]
    fn a_group_of_an_odt_is_carried_to_another_paragraph(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb"><office:automatic-styles><style:style style:name="sh" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff0000" style:wrap="run-through" style:horizontal-pos="from-left" style:horizontal-rel="paragraph" style:vertical-pos="from-top" style:vertical-rel="paragraph"/></style:style></office:automatic-styles><office:body><office:text><text:p>one</text:p><text:p>two<draw:g text:anchor-type="paragraph" draw:name="G"><draw:custom-shape draw:name="a" draw:style-name="sh" svg:x="30mm" svg:y="2mm" svg:width="20mm" svg:height="10mm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:custom-shape draw:name="b" draw:style-name="sh" svg:x="70mm" svg:y="2mm" svg:width="20mm" svg:height="10mm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></draw:g></text:p><text:p>three</text:p><text:p>four</text:p><text:p>five</text:p><text:p>six</text:p></office:text></office:body></office:document-content>"##;
            let (d, _) = odt::parse(content, "<office:document-styles/>", "");
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            assert_eq!(this.doc.drawing_dest(0), Some(typeset::InlineDest::Block(1)));
            let pxmm = PX_PER_MM * this.zoom;
            let b1 = this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Anchor && b.index == 1).cloned().expect("box");
            let r = this.drawing_rect(&b1);
            let (bx, by) = ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - this.scroll_mm) * pxmm + 14.0);
            // let go with the top of the group at the line of "five"
            let five = this.page.lines.iter().filter(|l| l.from_body).nth(4).expect("the fifth line").clone();
            let dy = five.y_mm + 1.0 - r[1];
            let steps = this.undo_stack.len();
            this.drag_for_check((bx, by), (bx, by + dy * pxmm));
            assert_eq!(this.doc.drawings().len(), 2);
            assert_eq!(this.doc.drawing_dest(0), Some(typeset::InlineDest::Block(4)), "the first shape");
            assert_eq!(this.doc.drawing_dest(1), Some(typeset::InlineDest::Block(4)), "the second shape");
            assert_eq!(this.doc.drawing_group(0), vec![0, 1], "still one group");
            assert_eq!(this.undo_stack.len(), steps + 1, "one drag is one step");
            // each stands where it was let go: the pointer's move, from the old place
            let boxes: Vec<_> = (0..2).map(|i| this.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Anchor && b.index == i).cloned().expect("box")).collect();
            let rects: Vec<_> = boxes.iter().map(|b| this.drawing_rect(b)).collect();
            assert!((rects[1][0] - rects[0][0] - 40.0).abs() < 0.3, "the shapes keep their distance: {rects:?}");
            assert!((rects[0][1] - (r[1] + dy)).abs() < 0.5, "{} {}", rects[0][1], r[1] + dy);
            this.undo_step();
            assert_eq!(this.doc.drawing_dest(0), Some(typeset::InlineDest::Block(1)));
            assert_eq!(this.doc.drawing_dest(1), Some(typeset::InlineDest::Block(1)));
        });
    }

    /// A drawing on a paragraph carried into a cell of a table joins the paragraph of that cell;
    /// carried out of the cell it goes to a paragraph of the body. One step of undo each
    #[gpui::test]
    fn a_drawing_is_carried_into_a_cell_and_out_of_it(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let cell = |s: &str| typeset::Cellbox {
                paragraphs: Document::plain(s).paragraphs().cloned().collect(),
                ..Default::default()
            };
            let mut d = Document::plain("one");
            if let typeset::Block::Para(p) = &mut d.blocks[0] {
                p.anchors.push(docx_box(20.0, 2.0, 20.0, 10.0));
            }
            d.blocks.push(typeset::Block::Table(typeset::Table { rows: vec![vec![cell("alpha beta"), cell("gamma delta")]], ..Default::default() }));
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            assert_eq!(this.doc.drawing_dest(0), Some(typeset::InlineDest::Block(0)));
            let pxmm = PX_PER_MM * this.zoom;
            let centre = |t: &Writer| {
                let b = t.drawing_boxes.iter().find(|b| b.kind == paper::BoxKind::Anchor).cloned().expect("box");
                let r = t.drawing_rect(&b);
                ((r[0] + r[2] / 2.0) * pxmm + 28.0, (r[1] + r[3] / 2.0 - t.scroll_mm) * pxmm + 14.0)
            };
            let (px, py) = centre(this);
            let line = this.page.lines.iter().find(|l| l.cell == Some((0, 0, 1))).expect("the cell's line").clone();
            let target = &line.body_cells()[3];
            let (tx, ty) = ((this.left_at(line.y_mm) + target.x_mm + 0.5) * pxmm + 28.0, (line.y_mm - this.scroll_mm - 1.0) * pxmm + 14.0);
            let steps = this.undo_stack.len();
            this.drag_for_check((px, py), (tx, ty));
            assert_eq!(this.doc.drawing_dest(0), Some(typeset::InlineDest::Cell { table: 0, row: 0, col: 1 }));
            let typeset::Block::Table(t) = &this.doc.blocks[1] else { panic!("table") };
            assert_eq!(t.rows[0][1].paragraphs[0].anchors.len(), 1, "the anchor joined the cell's paragraph");
            let typeset::Block::Para(p) = &this.doc.blocks[0] else { panic!("paragraph") };
            assert!(p.anchors.is_empty(), "it left the paragraph");
            assert_eq!(this.undo_stack.len(), steps + 1, "one drag is one step");
            // and out again: let go over the paragraph of the body
            let (px, py) = centre(this);
            let line = this.page.lines.iter().find(|l| l.from_body && l.cell.is_none()).expect("the body line").clone();
            let (tx, ty) = (px, (line.y_mm - this.scroll_mm - 1.0) * pxmm + 14.0);
            this.drag_for_check((px, py), (tx, ty));
            assert_eq!(this.doc.drawing_dest(0), Some(typeset::InlineDest::Block(0)));
            this.undo_step();
            assert_eq!(this.doc.drawing_dest(0), Some(typeset::InlineDest::Cell { table: 0, row: 0, col: 1 }));
        });
    }

    /// The header is edited where it stands on the page (Euro-Office): no panel, a caret in the
    /// text, a dashed line under the header, a press in the band puts the caret there and a
    /// press in the body ends the editing
    #[gpui::test]
    fn the_header_is_edited_in_place_without_a_panel(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = Document::plain("one\ntwo\nthree");
            let mut hp = typeset::Paragraph::default();
            hp.runs.push(typeset::Run { text: "社内資料".into(), size_pt: None, font: None, fmt: Default::default() });
            d.header.paragraphs = vec![hp];
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            assert!(this.hf_caret().is_none());
            this.open_hf(false);
            // the caret is on the first page's header line, at the start of the text
            this.hf_ed.move_to(0, false);
            let (x0, y0, _) = this.hf_caret().expect("caret");
            let line = &this.header_lines[0][0];
            assert!((y0 - (line.y_mm + line.dip_mm)).abs() < 0.01, "{y0}");
            // typing moves it right
            this.hf_ed.move_to(this.hf_ed.text().len(), false);
            let (x1, _, _) = this.hf_caret().expect("caret");
            assert!(x1 > x0 + 10.0, "{x0} {x1}");
            // the line stands between the header and the body, in the margin's own place
            let (above, lower) = this.hf_band(0);
            assert!(above >= this.pg.top_mm - 0.01 && lower <= this.pg.h_mm - this.pg.bottom_mm + 0.01, "{above} {lower}");
            // a press in the band puts the caret by the letters: left of the first letter
            let pxmm = PX_PER_MM * this.zoom;
            let left = this.left_at(this.page_tops[0] + 5.0);
            this.click_at_ctrl(28.0 + (left + 0.1) * pxmm, (line.y_mm - this.scroll_mm) * pxmm + 14.0, false, false);
            assert_eq!(this.hf_edit, Some(false));
            assert_eq!(this.hf_ed.cursor(), 0);
            // a press in the body ends the editing
            this.click_at_ctrl(28.0 + (left + 5.0) * pxmm, (this.pg.top_mm + 6.0 - this.scroll_mm) * pxmm + 14.0, false, false);
            assert_eq!(this.hf_edit, None);
            assert!(this.hf_caret().is_none());
            // pressed in the ribbon sense while the header is edited, and the footer's is not
            this.open_hf(false);
            assert!(this.toggled("edit-header") && !this.toggled("edit-footer"));
        });
    }

    /// The header that is edited is the one of the page that holds the caret: the first page's own,
    /// the even pages', the odd ones'. The status bar and the label name it, and the typing goes to
    /// that part and to no other
    #[gpui::test]
    fn the_header_being_edited_is_the_one_of_the_page(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let hf = |t: &str| {
                let mut p = typeset::Paragraph::default();
                p.runs.push(typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() });
                typeset::HeadFoot { paragraphs: vec![p], ..Default::default() }
            };
            let mut d = Document::plain(&vec!["行"; 140].join("\n"));
            d.header = hf("odd");
            d.title_pg = true;
            d.first_header = Some(hf("first"));
            d.even_odd = true;
            d.even_header = Some(hf("even"));
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            assert!(this.page_offsets.len() >= 3);
            let kinds = this.hf_kinds.clone();
            assert_eq!((kinds[0].part, kinds[1].part, kinds[2].part), (typeset::HfPart::First, typeset::HfPart::Even, typeset::HfPart::Default));
            this.open_hf(false);
            assert_eq!(this.hf_slot.1, typeset::HfPart::First);
            assert_eq!(this.hf_ed.text(), "first");
            assert_eq!(this.status.to_string(), ui::tf!("editing_hf_part", this.hf_label(false, 0)));
            // a press in the band of page 2 makes the even header the one that is edited
            let (x, y) = (this.pg.left_mm + 1.0, this.page_tops[1] + 2.0);
            assert!(this.hf_press(x, y));
            assert_eq!(this.hf_slot.1, typeset::HfPart::Even);
            assert_eq!(this.hf_ed.text(), "even");
            assert_eq!(this.status.to_string(), ui::tf!("editing_hf_part", this.hf_label(false, 1)));
            assert_eq!(this.hf_label(false, 1), crate::doc::hf_label_text(false, false, Some(true), None));
            // typing changes the even header alone
            this.hf_ed.move_to(this.hf_ed.text().len(), false);
            this.hf_ed.insert("!");
            let (key, part) = this.hf_slot;
            let text = this.hf_ed.text().to_string();
            typeset::set_paras_text(&mut this.doc.hf_part_mut(key, part, false).paragraphs, &text);
            assert_eq!(typeset::paras_text(&this.doc.even_header.as_ref().unwrap().paragraphs), "even!");
            assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "odd");
            assert_eq!(typeset::paras_text(&this.doc.first_header.as_ref().unwrap().paragraphs), "first");
        });
    }

    /// In the spread (two pages side by side) each page has the header of its own part at its own
    /// corner, and the body of an even page starts under the taller even header
    /// (2026-11-04: the even header stood under page 1 and the body of page 2 started at the top)
    #[gpui::test]
    fn each_page_of_the_spread_has_its_own_header_at_its_own_corner(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let hf = |lines: usize, t: &str| {
                let paragraphs = (0..lines)
                    .map(|i| {
                        let mut p = typeset::Paragraph::default();
                        p.runs.push(typeset::Run { text: format!("{t}{i}"), size_pt: None, font: None, fmt: Default::default() });
                        p
                    })
                    .collect();
                typeset::HeadFoot { paragraphs, ..Default::default() }
            };
            let mut d = Document::plain(&vec!["行"; 140].join("\n"));
            d.header = hf(1, "odd");
            d.even_odd = true;
            d.even_header = Some(hf(8, "even"));
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            this.run_cmd("multipage", cx);
            assert!(this.multipage);
            assert!(this.page_offsets.len() >= 3);
            // The two pages stand side by side: page 2 is at the right, at the top
            assert_eq!(this.page_tops[0], 0.0);
            assert_eq!(this.page_tops[1], 0.0);
            assert!(this.page_lefts[1] > this.pg.w_mm, "{:?}", this.page_lefts);
            assert!((this.page_tops[2] - this.pg.h_mm).abs() < 0.01 && this.page_lefts[2] == 0.0);
            // The header of page 2 is the even one, and the body of page 2 starts under it
            assert!(this.header_lines[1].len() >= 8, "{}", this.header_lines[1].len());
            let right = this.page_lefts[1];
            let first_of = |on_right: bool| {
                this.page
                    .lines
                    .iter()
                    .filter(|l| l.cells.first().is_some_and(|c| (c.x_mm >= right) == on_right))
                    .map(|l| l.y_mm)
                    .fold(f32::MAX, f32::min)
            };
            // (The body of page 1 starts under a header of one line, that of page 2 under eight)
            let (left_top, right_top) = (first_of(false), first_of(true));
            assert!(right_top - left_top > 20.0, "page 2 starts at {right_top}, page 1 at {left_top}");
        });
    }

    /// The label of the header or footer while it is edited says which one it is, as Euro-Office
    /// words it: the first page's, the odd and even pages', and the number of the section when
    /// there are several
    #[gpui::test]
    fn the_label_of_the_header_names_its_kind(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let t = crate::doc::hf_label_text;
            assert_eq!(t(false, false, None, None), ui::t!("hf_header"));
            assert_eq!(t(true, false, None, None), ui::t!("hf_footer"));
            assert_eq!(t(false, true, None, None), ui::t!("hf_first_header"));
            assert_eq!(t(true, true, Some(true), None), ui::t!("hf_first_footer"), "the first page wins");
            assert_eq!(t(false, false, Some(true), None), ui::t!("hf_even_header"));
            assert_eq!(t(true, false, Some(false), None), ui::t!("hf_odd_footer"));
            let with = t(false, false, None, Some(2));
            assert!(with.starts_with(ui::t!("hf_header")) && with.contains('2'), "{with}");
            // a document of one section carries no number, and a page that is not a first page
            // is a plain header
            let mut d = Document::plain("one\ntwo");
            d.title_pg = true;
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            assert_eq!(this.hf_label(false, 0), ui::t!("hf_first_header"));
            assert_eq!(this.hf_label(true, 0), ui::t!("hf_first_footer"));
        });
    }

    /// A drawing that stands on a paragraph is picked by a press, carried by a drag and dropped
    /// on the paragraph it is let go on: its anchor goes there, and the new place is the offset
    /// from that paragraph. One drag is one step of undo
    #[gpui::test]
    fn a_drawing_on_a_paragraph_is_picked_and_dragged(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (px, py) = with_drawing(this);
            let before = this.doc.drawings()[0].clone();
            let steps = this.undo_stack.len();
            // press: it is picked, and the text is left alone
            this.click_at_ctrl(px, py, false, false);
            assert_eq!(this.draw_sel, Some((paper::BoxKind::Anchor, 0)));
            assert!(this.draw_drag.is_some());
            this.draw_drag = None;
            // a drag 20mm to the right and 3mm up, so that its top stays on the first paragraph
            let pxmm = PX_PER_MM * this.zoom;
            let box0 = this.drawing_boxes[0].clone();
            this.drag_for_check((px, py), (px + 20.0 * pxmm, py - 3.0 * pxmm));
            let after = this.doc.drawings()[0].clone();
            assert_eq!(this.doc.drawing_home(0), Some(0));
            assert!((after.x_mm - before.x_mm - 20.0).abs() < 0.2, "{before:?} {after:?}");
            assert!((after.y_mm - before.y_mm + 3.0).abs() < 0.2, "{before:?} {after:?}");
            let box1 = this.drawing_boxes[0].clone();
            assert!((box1.x_mm - box0.x_mm - 20.0).abs() < 0.2 && (box1.y_mm - box0.y_mm + 3.0).abs() < 0.2, "{box0:?} {box1:?}");
            assert!(this.dirty);
            assert_eq!(this.undo_stack.len(), steps + 1, "one drag is one step");
            // undo gives the old place back
            this.undo_step();
            assert_eq!(this.doc.drawings()[0], before);
        });
    }

    #[gpui::test]
    fn a_drawing_dropped_on_another_paragraph_is_anchored_there(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (px, py) = with_drawing(this);
            let pxmm = PX_PER_MM * this.zoom;
            let before = this.drawing_boxes[0].clone();
            assert_eq!(this.doc.drawing_home(0), Some(0));
            // let go 40mm lower: on a later paragraph
            this.drag_for_check((px, py), (px, py + 40.0 * pxmm));
            let home = this.doc.drawing_home(0).expect("still on a paragraph");
            assert!(home > 0, "it should be anchored on a later paragraph, not {home}");
            // and it is where it was let go, wherever the anchor is
            let after = this.drawing_boxes[0].clone();
            assert!((after.x_mm - before.x_mm).abs() < 0.2, "{before:?} {after:?}");
            assert!((after.y_mm - before.y_mm - 40.0).abs() < 0.5, "{before:?} {after:?}");
        });
    }

    /// The pages of the screen are the pages of the print, also for the drawings: the sheet that
    /// was put under each other page by page is not cut into pages again (a landscape section
    /// among upright ones gave one page more, and every drawing after it was one page off)
    #[gpui::test]
    fn the_drawings_after_a_landscape_section_are_on_the_page_of_the_print(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let tall = typeset::PageSetup::default();
            let mut wide = tall;
            std::mem::swap(&mut wide.w_mm, &mut wide.h_mm);
            wide.left_mm += 7.0;
            // (the last section has another top margin: each page uses that of its own section)
            let mut last = tall;
            last.top_mm += 9.0;
            let mut d = Document::plain(&vec!["line"; 140].join("\n"));
            let mut n = 0;
            for b in &mut d.blocks {
                let typeset::Block::Para(p) = b else { continue };
                n += 1;
                let page = match n { 30 | 90 => tall, 60 | 110 => wide, _ => continue };
                p.sect = Some(typeset::SectionBreak { raw: String::new(), page, continuous: false, hf: Default::default() });
            }
            for at in [70, 100, 135] {
                if let typeset::Block::Para(p) = &mut d.blocks[at] {
                    p.anchors.push(docx_box(60.0, 5.0, 30.0, 20.0).replace("box7", &format!("box{at}")));
                }
            }
            // One that starts below its page is carried over to the next page
            if let typeset::Block::Para(p) = &mut d.blocks[5] {
                p.anchors.push(docx_box(60.0, 260.0, 30.0, 20.0).replace("box7", "low"));
            }
            d.page = Some(last);
            this.native = false;
            this.view_only = false;
            this.pg = last;
            this.set_doc(d);
            this.lay();
            let (flat, page, _) = paper::doc_to_sheet(&this.doc, None).expect("not laid out");
            let print = paper::drawing_boxes(&this.doc, &flat, page);
            assert_eq!((print.len(), this.drawing_boxes.len()), (4, 4));
            for (a, b) in print.iter().zip(&this.drawing_boxes) {
                assert_eq!(a.page, b.page, "{a:?} {b:?}");
                assert!((a.y_mm - b.y_mm).abs() < 0.1 && (a.x_mm - b.x_mm).abs() < 0.1, "{a:?} {b:?}");
            }
            // What is drawn stands in its frame, on paper and on the screen
            for (shapes, boxes) in [(paper::foreign_shapes(&this.doc, &flat, page), &print), (this.foreign.clone(), &this.drawing_boxes)] {
                for b in boxes {
                    assert!(shapes.iter().any(|s| s.page == b.page && (s.y_mm - b.y_mm).abs() < 0.1 && (s.x_mm - b.x_mm).abs() < 0.1), "{b:?}");
                }
            }
            assert_eq!(this.sheet_pagination().offsets, this.page_tops);
            // Carried down to a page with another left margin, it follows the pointer: x counts
            // from the left edge of the text of the page the pointer is on
            let (up, down) = (this.page_top(0) + 50.0, this.page_top(1) + 50.0);
            assert!((this.left_at(down) - this.left_at(up) - 7.0).abs() < 0.01);
            let r = this.drawing_drag_rect(&crate::drawing_pick::DrawDrag {
                kind: paper::BoxKind::Anchor, index: 0, grab: crate::drawing_pick::DrawGrab::Move, from: (10.0, up), now: (3.0, down), start: [40.0, up, 30.0, 20.0],
            });
            assert!((r[0] - 40.0).abs() < 0.01, "{r:?}");
        });
    }

    /// A drawing let go above the first line of a page stands on that page, not on the last
    /// paragraph of the page before
    #[gpui::test]
    fn a_drawing_dropped_at_the_top_of_a_page_belongs_to_that_page(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            with_drawing(this);
            let mut d = this.doc.clone();
            if let typeset::Block::Para(p) = &mut d.blocks[3] {
                p.page_break_before = true;
            }
            this.set_doc(d);
            this.lay();
            let r = this.drawing_rect(&this.drawing_boxes[0].clone());
            let pxmm = PX_PER_MM * this.zoom;
            let at = ((r[0] + 15.0) * pxmm + 28.0, (r[1] + 10.0 - this.scroll_mm) * pxmm + 14.0);
            let down = this.page_top(1) + 3.0 - r[1];
            this.drag_for_check(at, (at.0, at.1 + down * pxmm));
            assert_eq!(this.doc.drawing_home(0), Some(3));
            let b = this.drawing_boxes[0].clone();
            assert!(b.page == 1 && (b.y_mm - 3.0).abs() < 0.2, "{b:?}");
        });
    }

    /// Escape lets a picked drawing go
    #[gpui::test]
    fn escape_lets_a_picked_drawing_go(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let (px, py) = with_drawing(this);
            this.click_at_ctrl(px, py, false, false);
            this.draw_drag = None;
            assert!(this.draw_sel.is_some());
            this.cancel_now(cx);
            assert_eq!(this.draw_sel, None);
        });
    }

    #[gpui::test]
    fn a_handle_of_a_picked_drawing_changes_its_size(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (px, py) = with_drawing(this);
            let pxmm = PX_PER_MM * this.zoom;
            this.click_at_ctrl(px, py, false, false);
            this.draw_drag = None;
            let r = this.drawing_rect(&this.drawing_boxes[0].clone());
            // the bottom right handle
            let hx = (r[0] + r[2]) * pxmm + 28.0;
            let hy = (r[1] + r[3] - this.scroll_mm) * pxmm + 14.0;
            let before = this.doc.drawings()[0].clone();
            this.drag_for_check((hx, hy), (hx + 10.0 * pxmm, hy + 5.0 * pxmm));
            let after = this.doc.drawings()[0].clone();
            assert!((after.w_mm - before.w_mm - 10.0).abs() < 0.2 && (after.h_mm - before.h_mm - 5.0).abs() < 0.2, "{before:?} {after:?}");
            // the top left corner stays
            assert!((after.x_mm - before.x_mm).abs() < 0.2 && (after.y_mm - before.y_mm).abs() < 0.2, "{before:?} {after:?}");
        });
    }

    #[gpui::test]
    fn the_delete_key_deletes_a_picked_drawing_and_undo_brings_it_back(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (px, py) = with_drawing(this);
            // nothing picked: the key is for the text
            assert!(!this.drawing_delete_selected());
            this.click_at_ctrl(px, py, false, false);
            this.draw_drag = None;
            assert!(this.drawing_delete_selected());
            assert!(this.doc.drawings().is_empty() && this.draw_sel.is_none());
            this.undo_step();
            assert_eq!(this.doc.drawings().len(), 1);
            // a click away from it lets it go
            this.click_at_ctrl(px, py, false, false);
            this.draw_drag = None;
            assert!(this.draw_sel.is_some());
            this.click_at_ctrl(px + 100.0 * PX_PER_MM * this.zoom, py, false, false);
            assert!(this.draw_sel.is_none());
        });
    }

    /// A dragged drawing is saved where it was dropped, in a docx and in an odt
    #[gpui::test]
    fn a_dragged_drawing_is_saved_where_it_was_dropped(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (px, py) = with_drawing(this);
            let pxmm = PX_PER_MM * this.zoom;
            this.drag_for_check((px, py), (px + 20.0 * pxmm, py));
            let want = this.doc.drawings()[0].x_mm;
            assert!((want - 80.0).abs() < 0.2, "{want}");
            let dir = std::env::temp_dir().join(format!("writer-drawing-drag-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            let part = |f: &std::path::Path, name: &str| -> String {
                let mut z = zip::ZipArchive::new(std::fs::File::open(f).expect("saved")).expect("zip");
                let mut c = String::new();
                std::io::Read::read_to_string(&mut z.by_name(name).expect(name), &mut c).expect("text");
                c
            };
            let odt = dir.join("d.odt");
            this.save_odt(odt.clone());
            let c = part(&odt, "content.xml");
            assert!(c.contains(r#"svg:x="80mm""#), "{c}");
            let docx = dir.join("d.docx");
            this.save_to(docx.clone());
            let c = part(&docx, "word/document.xml");
            assert!(c.contains("<wp:posOffset>2880000</wp:posOffset>"), "{c}");
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// A hidden section of an odt stays between the same paragraphs while the user edits the
    /// paragraphs before it (Enter, and joining two paragraphs again)
    #[gpui::test]
    fn a_hidden_section_keeps_its_place_while_paragraphs_are_added_before_it(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = Document::plain("alpha\nbeta\ngamma");
            let hidden = Document::plain("secret").blocks;
            d.hidden_sections.push(typeset::HiddenSection { at: 1, name: "S1".into(), display: "none".into(), blocks: hidden, ..Default::default() });
            let (bytes, _) = odt::write_bytes(&d).expect("odt");
            let dir = std::env::temp_dir().join(format!("writer-hidden-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            this.open_odt(&dir.join("h.odt"), bytes);
            this.release_lock();
            this.view_only = false;
            this.native = false;
            assert_eq!(this.doc.hidden_sections.len(), 1);
            // Enter at the start of "alpha": a paragraph is added before the section
            this.before_edit(true);
            this.ed.move_to(0, false);
            this.ed.insert("\n");
            this.on_edited();
            let to = dir.join("out.odt");
            this.save_odt(to.clone());
            let mut z = zip::ZipArchive::new(std::fs::File::open(&to).expect("saved")).expect("zip");
            let mut c = String::new();
            std::io::Read::read_to_string(&mut z.by_name("content.xml").expect("content"), &mut c).expect("text");
            let _ = std::fs::remove_dir_all(&dir);
            let (alpha, sec, beta) = (c.find("alpha").expect("alpha"), c.find("<text:section").expect("section"), c.find("beta").expect("beta"));
            assert!(alpha < sec && sec < beta, "the section left its place: {c}");
            // The section is still between "alpha" and "beta": it is the block after them
            assert_eq!(this.doc.hidden_sections[0].at, 2, "{:?}", this.doc.hidden_sections[0].at);
        });
    }

    /// Every kind of page shape is saved as itself, in an odt and in a docx: nothing turns into
    /// a rectangle, and a kind that no file holds is said in the notes
    #[gpui::test]
    fn every_kind_of_page_shape_is_saved_as_itself(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("writer-kind-save-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            this.open_odt(&dir.join("contextual-off-neighbour.odt"), include_bytes!("../../odt/testdata/contextual-off-neighbour.odt").to_vec());
            this.release_lock();
            this.view_only = false;
            this.native = false;
            let part = |f: &std::path::Path, name: &str| -> String {
                let mut z = zip::ZipArchive::new(std::fs::File::open(f).expect("saved")).expect("zip");
                let mut c = String::new();
                std::io::Read::read_to_string(&mut z.by_name(name).expect(name), &mut c).expect("text");
                c
            };
            // (the kind the app has, what the odt says, what the docx says)
            let mut curve = box_h(0, 25.0, 60.0);
            curve.look.kind = "path".into();
            let mut p0 = book::PathPoint::at(0.0, 1.0);
            p0.c_out = Some((0.0, 0.0));
            let mut p1 = book::PathPoint::at(1.0, 1.0);
            p1.c_in = Some((1.0, 0.0));
            curve.look.points = vec![p0, p1, book::PathPoint::at(0.0, 1.0)];
            let mut shapes: Vec<(typeset::DocShape, &str, &str)> = [
                ("rect", r#"draw:type="rectangle""#, r#"prst="rect""#),
                ("ellipse", r#"draw:type="ellipse""#, r#"prst="ellipse""#),
                ("roundRect", r#"draw:type="round-rectangle""#, r#"prst="roundRect""#),
                ("diamond", r#"draw:type="diamond""#, r#"prst="diamond""#),
                ("rightArrow", r#"draw:type="right-arrow""#, r#"prst="rightArrow""#),
                ("triangle", r#"draw:type="isosceles-triangle""#, r#"prst="triangle""#),
                ("wave", "draw:enhanced-path=", r#"prst="wave""#),
            ]
            .iter()
            .map(|(k, odf, docx)| {
                let mut s = box_h(0, 25.0, 60.0);
                s.look.kind = k.to_string();
                (s, *odf, *docx)
            })
            .collect();
            shapes.push((curve, " C ", "<a:cubicBezTo>"));
            let mut line = box_h(0, 25.0, 60.0);
            line.look.kind = "line".into();
            shapes.push((line, "<draw:line ", r#"prst="line""#));
            for (sp, odf, docx) in shapes {
                let kind = sp.look.kind.clone();
                this.notes.clear();
                this.doc.shapes = vec![sp];
                let to = dir.join("out.odt");
                this.save_odt(to.clone());
                let c = part(&to, "content.xml");
                assert!(c.contains(odf) && !(kind != "rect" && c.contains(r#"draw:type="rectangle""#)), "{kind}: {c}");
                assert!(this.notes.is_empty(), "{kind}: {:?}", this.notes);
                let to = dir.join("out.docx");
                this.save_to(to.clone());
                let c = part(&to, "word/document.xml");
                assert!(c.contains(docx), "{kind}: {c}");
                assert!(this.notes.is_empty(), "{kind}: {:?}", this.notes);
            }
            // A kind that no file holds is said in both
            let mut odd = box_h(0, 25.0, 60.0);
            odd.look.kind = "noSuchKind".into();
            this.doc.shapes = vec![odd];
            this.save_odt(dir.join("odd.odt"));
            assert!(this.notes.iter().any(|n| n.contains("保存で失われる")), "{:?}", this.notes);
            this.notes.clear();
            this.save_to(dir.join("odd.docx"));
            assert!(this.notes.iter().any(|n| n.contains("保存で失われる")), "{:?}", this.notes);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }
}

/// 手引きに「できます」と書いてあった分の実装(2026-09-02)。
/// Home/End・表の Tab・脚注・図表番号・コメント削除の取り消し・
/// 記入欄の種類・保護の4択・拾って開く・日付の1手・筆の取り消し
#[cfg(test)]
mod as_the_manual_says_tests {
    use crate::*;

    fn open(cx: &mut gpui::TestAppContext, text: &str) -> gpui::Entity<Writer> {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(Document::plain(text));
        });
        w
    }

    /// The app's own recording (per paragraph) on a document that already has
    /// tracked changes from a file: the changes of the file stay, the new ones
    /// are added as `w:ins` and `w:del` by the user, and the numbers are unique
    /// (ECMA-376 17.13.5)
    #[gpui::test]
    fn recorded_changes_are_added_to_the_changes_of_the_file(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = Document::plain("abCDef\nsecond");
            // The file had "CD" inserted by Aki and "XY" deleted after "ab" by Bo
            if let typeset::Block::Para(p) = &mut d.blocks[0] {
                let mk = |k, a: &str, n| typeset::Revision::new(k, a, Some("2026-10-30T09:00:00Z".into()), n);
                p.mark_inserted(2, 4, &mk(typeset::RevKind::Ins, "Aki", 0));
                let look = p.runs[0].clone();
                p.push_deleted(2, mk(typeset::RevKind::Del, "Bo", 1), "XY", &look);
            }
            this.native = false;
            this.set_doc(d);
            // Recording starts; the user changes the second paragraph and adds one
            this.track = true;
            this.track_base = Some(crate::track::TrackBase::of(&this.doc));
            this.ed.move_to(this.ed.text().len(), false);
            type_in(this, "!");
            this.ed.move_to(this.ed.text().len(), false);
            type_in(this, "\nthird");
            let out = this.doc_for_save(None);
            let xml = ooxml::write_document_xml(&out);
            // The old changes are still there, with their authors
            assert!(xml.contains(r#"w:author="Aki""#) && xml.contains(r#"w:author="Bo""#), "{xml}");
            assert!(xml.contains("XY"), "{xml}");
            // The new ones are by the user: the change of "second", and a new paragraph
            let user = ui::author_name();
            assert!(xml.matches(&format!(r#"w:author="{user}""#)).count() >= 3, "{xml}");
            // The date is a local wall clock with a Z: it ends in `:00Z`
            assert!(xml.contains(r#":00Z""#), "{xml}");
            assert!(xml.contains("<w:rPr><w:ins "), "the new paragraph's mark: {xml}");
            // Every number is used once
            let mut ids: Vec<&str> = xml.match_indices(" w:id=\"").map(|(i, _)| &xml[i + 7..i + 7 + xml[i + 7..].find('"').unwrap()]).collect();
            let n = ids.len();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), n, "{xml}");
            // And the file reads again, with all the changes
            let (back, _) = ooxml::parse_document_xml(&xml);
            assert_eq!(back.body_text(), "abCDef\nsecond!\nthird");
            let ps: Vec<_> = back.paragraphs().collect();
            assert_eq!(ps[0].rev.deleted.len(), 1);
            assert!(ps[2].runs.iter().all(|r| r.fmt.rev.is_some() || r.text.is_empty()));
        });
    }

    /// 打鍵の道(before_edit → 入力 → on_edited)
    fn type_in(this: &mut Writer, s: &str) {
        this.before_edit(true);
        this.ed.insert(s);
        this.on_edited();
    }

    fn doc_with_table(cols: &[&str]) -> Document {
        let cell = |s: &str| typeset::Cellbox {
            paragraphs: vec![typeset::Paragraph {
                runs: vec![typeset::Run {
                    text: s.into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut d = Document::plain("本文");
        d.blocks.push(typeset::Block::Table(typeset::Table {
            col_mm: vec![],
            rows: vec![cols.iter().map(|c| cell(c)).collect()],
            ..Default::default()
        }));
        d
    }

    /// Home / End は見た目の行の頭・末尾へ。2度押しで段落の頭・末尾へ
    #[gpui::test]
    fn home_and_end_go_to_the_line_then_the_paragraph(cx: &mut gpui::TestAppContext) {
        // 折り返す長い段落を2つ
        let long: String = "あ".repeat(120);
        let w = open(cx, &format!("{long}\n{long}"));
        w.update(cx, |this, _| {
            let second = long.len() + 1; // 2つ目の段落の頭
            let mid = second + "あ".len() * 60; // 2つ目の段落の真ん中あたりの行
            this.ed.move_to(mid, false);
            this.line_home_end(false);
            let ls = this.ed.cursor();
            assert!(ls > second && ls < mid, "行頭へ動いていない: {ls}");
            this.line_home_end(false);
            assert_eq!(this.ed.cursor(), second, "2度目の Home で段落の頭へ行かない");
            this.ed.move_to(mid, false);
            this.line_home_end(true);
            let le = this.ed.cursor();
            assert!(le > mid && le < this.ed.text().len(), "行末へ動いていない: {le}");
            this.line_home_end(true);
            assert_eq!(this.ed.cursor(), this.ed.text().len(), "2度目の End で段落の末尾へ行かない");
            // 1つ目の段落の末尾で止まる(文書の末尾ではない)
            this.ed.move_to(3, false);
            this.line_home_end(true);
            this.line_home_end(true);
            assert_eq!(this.ed.cursor(), long.len(), "段落をまたいで動いた");
        });
    }

    /// Shift+Home / Shift+End select to the start / end of the line, Shift+PageDown by a page
    #[gpui::test]
    fn shift_home_end_and_page_select_text(cx: &mut gpui::TestAppContext) {
        let long: String = "あ".repeat(120);
        let w = open(cx, &format!("{long}\n{long}"));
        w.update(cx, |this, _| {
            let second = long.len() + 1;
            let mid = second + "あ".len() * 60;
            this.ed.move_to(mid, false);
            this.line_home_end_select(false, true);
            let sel = this.ed.selection();
            assert!(sel.end == mid && sel.start > second && sel.start < mid, "Shift+Home: {sel:?}");
            this.ed.move_to(mid, false);
            this.line_home_end_select(true, true);
            let sel = this.ed.selection();
            assert!(sel.start == mid && sel.end > mid && sel.end < this.ed.text().len(), "Shift+End: {sel:?}");
            this.ed.move_to(0, false);
            this.page_move_select(true, true);
            let sel = this.ed.selection();
            assert!(sel.start == 0 && sel.end > 0, "Shift+PageDown selects nothing: {sel:?}");
            let end = sel.end;
            this.page_move_select(false, true);
            assert!(this.ed.selection().end < end, "Shift+PageUp does not shrink it");
        });
    }

    /// 表の中の Tab は隣のセルへ。最後のセルでは行を足す。Shift+Tab は前へ
    #[gpui::test]
    fn tab_moves_between_cells_and_adds_a_row_at_the_end(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(doc_with_table(&["品名", "金額"]));
            this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
            assert!(this.cell_step(true), "表の中なのに Tab が効かない");
            assert_eq!(this.target, Target::Cell { table: 0, row: 0, col: 1 });
            assert_eq!(this.ed.selection(), 0.."金額".len(), "動いた先の字が選ばれていない");
            // 最後のセルで Tab → 行が増えてそこへ
            assert!(this.cell_step(true));
            assert_eq!(this.doc.tables().next().unwrap().rows.len(), 2, "行が増えていない");
            assert_eq!(this.target, Target::Cell { table: 0, row: 1, col: 0 });
            // Shift+Tab で戻る
            assert!(this.cell_step(false));
            assert_eq!(this.target, Target::Cell { table: 0, row: 0, col: 1 });
            assert!(this.cell_step(false));
            assert_eq!(this.target, Target::Cell { table: 0, row: 0, col: 0 });
            // 最初のセルでは動かない(表の中なので Tab の字下げにもならない)
            assert!(this.cell_step(false));
            assert_eq!(this.target, Target::Cell { table: 0, row: 0, col: 0 });
            // 足した行は Ctrl+Z で戻る
            this.undo_step();
            assert_eq!(this.doc.tables().next().unwrap().rows.len(), 1, "足した行が戻らない");
            // 本文では Tab は表の仕事をしない
            this.switch_target(Target::Body);
            assert!(!this.cell_step(true));
        });
    }

    /// A footnote without a selection: the mark goes in and the text is typed in the note. Undo
    /// takes the text away, and then the mark
    #[gpui::test]
    fn a_footnote_at_the_caret_is_typed_on_the_page(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "あいう");
        w.update(cx, |this, cx| {
            this.ed.move_to(3, false);
            this.run_cmd("footnote", cx);
            assert_eq!(this.doc.footnotes.len(), 1, "印が入っていない");
            assert_eq!(this.doc.body_text(), "あいう", "本文が変わった");
            assert_eq!(this.note_here(), Some(0), "the caret is not in the note");
            let mark_at = this.doc.paragraphs().next().unwrap().runs.iter()
                .position(|r| r.fmt.footnote.is_some());
            assert_eq!(mark_at, Some(1), "印の位置が違う: {mark_at:?}");
            this.before_edit(true);
            this.editor().insert("出典は年報");
            this.on_edited();
            let note: String = this.doc.footnotes[0].paragraphs.iter()
                .flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect();
            assert_eq!(note, "出典は年報", "注の文が入らない");
            this.undo_step();
            assert!(typeset::paras_text(&this.doc.footnotes[0].paragraphs).is_empty(), "the text of the note");
            this.undo_step();
            assert!(this.doc.footnotes.is_empty(), "Ctrl+Z で印が消えない");
            assert_eq!(this.doc.body_text(), "あいう");
        });
    }

    /// 図表番号: 表の中では「表 n」。図とは別に数える
    #[gpui::test]
    fn a_caption_inside_a_table_says_table(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.native = false;
            this.set_doc(doc_with_table(&["品名", "金額"]));
            this.switch_target(Target::Cell { table: 0, row: 0, col: 1 });
            this.run_cmd("caption", cx);
            let body = this.doc.body_text();
            assert!(body.contains(&ui::tf!("table_caption", 1)), "表 1 が入らない: {body}");
            assert!(!body.contains(&ui::tf!("figure", 1)), "図の番号になった: {body}");
            assert_eq!(this.target, Target::Body, "本文へ戻っていない");
            // 段落は表の直後
            let after_table = this.doc.blocks.iter()
                .position(|b| matches!(b, typeset::Block::Table(_))).unwrap() + 1;
            assert!(matches!(&this.doc.blocks[after_table],
                typeset::Block::Para(p) if p.runs[0].text == ui::tf!("table_caption", 1)),
                "表の直後に入っていない");
            this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
            this.run_cmd("caption", cx);
            assert!(this.doc.body_text().contains(&ui::tf!("table_caption", 2)), "2つ目が 2 にならない");
            // 本文の図は 1 から
            this.ed.move_to(0, false);
            this.run_cmd("caption", cx);
            assert!(this.doc.body_text().contains(&ui::tf!("figure", 1)), "図は別に数える");
            this.undo_step();
            assert!(!this.doc.body_text().contains(&ui::tf!("figure", 1)), "Ctrl+Z で戻らない");
        });
    }

    /// コメントを削除は Ctrl+Z で戻る
    #[gpui::test]
    fn deleting_comments_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "本文");
        w.update(cx, |this, cx| {
            if let Some(typeset::Block::Para(p)) = this.doc.blocks.first_mut() {
                p.comments.push(typeset::Comment { author: "検査".into(), text: "直す".into(), ..Default::default() });
            }
            this.run_cmd("co-delcomment", cx);
            assert!(this.doc.paragraphs().next().unwrap().comments.is_empty(), "消えていない");
            this.undo_step();
            assert_eq!(this.doc.paragraphs().next().unwrap().comments.len(), 1, "Ctrl+Z で戻らない");
        });
    }

    /// A new comment gets the time of Add as its date; editing keeps the date; Cancel of a new
    /// comment leaves none
    #[gpui::test]
    fn a_comment_has_the_date_of_adding_and_editing_keeps_it(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "本文");
        w.update(cx, |this, cx| {
            let first = |this: &Writer| this.doc.paragraphs().next().unwrap().comments.first().cloned();
            // Cancel of a new comment: nothing remains
            this.run_cmd("co-addcomment", cx);
            this.cmt_ed.insert("消す");
            this.on_edited();
            assert!(first(this).is_some());
            this.cmt_cancel();
            assert!(first(this).is_none(), "the cancelled comment remains");
            // Add: the date is now (within a minute)
            this.run_cmd("co-addcomment", cx);
            this.cmt_ed.insert("残す");
            this.on_edited();
            this.cmt_add();
            let c = first(this).expect("no comment");
            let (now_secs, now_clock) = book::tz::local_now();
            let want = typeset::Comment::parse_date(&now_clock).unwrap();
            let got = c.wall_clock().expect("the comment has no date");
            assert!(got == want || { let (y, mo, d, h, mi) = got; (y, mo, d, h, mi) == typeset::Comment::parse_date(&book::tz::local_at(now_secs - 60, &book::tz::machine_zone())).unwrap() }, "{got:?} vs {want:?}");
            // Edit: the text changes, the date stays
            if let Some(typeset::Block::Para(p)) = this.doc.blocks.first_mut() {
                p.comments[0].date = Some("2020-01-02T03:04:00".into());
            }
            this.cmt_open(0, Some(0));
            this.cmt_ed = Editor::new("直した");
            this.on_edited();
            this.cmt_add();
            let c = first(this).unwrap();
            assert_eq!(c.text, "直した");
            assert_eq!(c.date.as_deref(), Some("2020-01-02T03:04:00"), "editing changed the date");
        });
    }

    /// 保護は一覧から4種+解除を選ぶ。種類ごとに通す物が違う
    #[gpui::test]
    fn protection_is_picked_from_a_list_and_each_kind_behaves(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "本文の字");
        w.update(cx, |this, cx| {
            this.run_cmd("prot-doc", cx);
            assert_eq!(this.open_list, Some("prot-doc"), "一覧が開かない");
            let keys: Vec<String> = this.list_items("prot-doc").into_iter().map(|(k, _)| k).collect();
            assert_eq!(keys, ["off", "readOnly", "comments", "trackedChanges", "forms"]);
            // 読み取り専用: 打鍵が戻る
            this.choose_list("prot-doc", "readOnly", cx);
            assert_eq!(this.doc.protection.as_deref(), Some("readOnly"));
            assert!(this.toggled("prot-doc"));
            this.ed.move_to(4, false);
            type_in(this, "か");
            assert_eq!(this.doc.body_text(), "本文の字", "読み取り専用なのに打てた");
            // コメントだけ: 本文は打てず、コメントは付く
            this.run_cmd("prot-doc", cx);
            this.choose_list("prot-doc", "comments", cx);
            type_in(this, "か");
            assert_eq!(this.doc.body_text(), "本文の字", "コメントだけなのに打てた");
            assert_eq!(this.status.to_string(), ui::t!("blocked_comments_mode"));
            this.run_cmd("co-addcomment", cx);
            assert!(this.cmt_edit, "コメントの欄が開かない");
            this.cmt_ed.insert("ここを直す");
            this.on_edited();
            assert_eq!(this.doc.paragraphs().next().unwrap().comments.len(), 1, "コメントが付かない");
            this.cmt_edit = false;
            // 変更履歴つき: 打てて、記録が始まり、止められない
            this.run_cmd("prot-doc", cx);
            this.choose_list("prot-doc", "trackedChanges", cx);
            assert!(this.track, "記録が始まらない");
            this.ed.move_to(this.ed.text().len(), false);
            type_in(this, "か");
            assert_eq!(this.doc.body_text(), "本文の字か", "変更履歴つきなのに打てない");
            this.run_cmd("track-changes", cx);
            assert!(this.track, "保護中に記録を止められた");
            // 解除
            this.run_cmd("prot-doc", cx);
            this.choose_list("prot-doc", "off", cx);
            assert_eq!(this.doc.protection, None);
            assert!(!this.toggled("prot-doc"));
        });
    }

    /// 記入欄の記入だけ: 欄の中は打てて、外は打てない。チェックは切り替わる
    #[gpui::test]
    fn forms_protection_allows_typing_only_inside_fields(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "氏名: 山田 / 同意: ");
        w.update(cx, |this, cx| {
            // 「山田」を欄にする
            let at = "氏名: ".len();
            this.ed.move_to(at, false);
            this.ed.move_to(at + "山田".len(), true);
            this.run_cmd("form-text", cx);
            // 末尾にチェックの欄
            this.ed.move_to(this.ed.text().len(), false);
            this.run_cmd("form-checkbox", cx);
            assert!(this.ed.text().ends_with("☐"), "チェックの欄が入らない: {}", this.ed.text());
            this.run_cmd("prot-doc", cx);
            this.choose_list("prot-doc", "forms", cx);
            // 欄の外
            this.ed.move_to(0, false);
            type_in(this, "×");
            assert!(!this.doc.body_text().contains('×'), "欄の外で打てた");
            assert_eq!(this.status.to_string(), ui::t!("blocked_forms_mode"));
            // 欄の中
            this.ed.move_to(at + "山田".len(), false);
            type_in(this, "花子");
            assert!(this.doc.body_text().contains("山田花子"), "欄の中で打てない: {}", this.doc.body_text());
            // チェックはボタンでも空白キーでも切り替わる
            this.ed.move_to(this.ed.text().len(), false);
            this.run_cmd("form-checkbox", cx);
            assert!(this.ed.text().ends_with("☑"), "ボタンで切り替わらない");
            type_in(this, " ");
            assert!(this.ed.text().ends_with("☐"), "空白キーで切り替わらない: {}", this.ed.text());
            // 元の字にある空白は4つ。増えていない
            assert_eq!(this.ed.text().matches(' ').count(), 4, "空白の字が入った: {}", this.ed.text());
            // 新しい欄は置けない
            let before = this.doc.body_text();
            this.ed.move_to(0, false);
            this.run_cmd("form-text", cx);
            assert_eq!(this.doc.body_text(), before, "保護中に欄が増えた");
        });
    }

    /// ラジオボタンはラジオの種類で入り、空白キーで切り替わる
    #[gpui::test]
    fn a_radio_button_keeps_its_kind_and_toggles(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "選ぶ: ");
        w.update(cx, |this, cx| {
            this.ed.move_to(this.ed.text().len(), false);
            this.run_cmd("form-radio", cx);
            let kinds: Vec<_> = this.doc.paragraphs().flat_map(|p| &p.runs)
                .filter_map(|r| r.fmt.sdt.as_ref().map(|s| s.kind)).collect();
            assert!(kinds.contains(&typeset::SdtKind::Radio), "ラジオで入らない: {kinds:?}");
            assert!(this.ed.text().ends_with("☐"));
            type_in(this, " ");
            assert!(this.ed.text().ends_with("☑"), "空白で切り替わらない: {}", this.ed.text());
            this.run_cmd("form-radio", cx);
            assert!(this.ed.text().ends_with("☐"), "ボタンで切り替わらない");
        });
    }

    /// ドロップダウンは打てない。ボタンで次の選択肢へ回る
    #[gpui::test]
    fn a_dropdown_cannot_be_typed_into(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "色: ");
        w.update(cx, |this, cx| {
            this.ed.move_to(this.ed.text().len(), false);
            this.insert_sdt(typeset::SdtKind::Dropdown, vec!["赤".into(), "青".into()]);
            // A new list is blank: a first choice in it would look like an answer
            assert_eq!(this.doc.body_text().trim_end(), "色:");
            this.run_cmd("form-dropdown", cx);
            assert_eq!(this.doc.body_text(), "色: 赤");
            type_in(this, "x");
            assert_eq!(this.doc.body_text(), "色: 赤", "ドロップダウンに打てた");
            assert_eq!(this.status.to_string(), ui::t!("dropdown_pick_only"));
            this.run_cmd("form-dropdown", cx);
            assert_eq!(this.doc.body_text(), "色: 青", "ボタンで回らない");
        });
    }

    /// Ctrl+; の日付は打鍵とは別の1手
    #[gpui::test]
    fn the_date_stamp_is_its_own_undo_step(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "あいう");
        w.update(cx, |this, cx| {
            this.ed.move_to(3, false);
            type_in(this, "か");
            this.insert_stamp(false, cx);
            assert!(this.doc.body_text().len() > "あかいう".len(), "日付が入らない");
            this.undo_step();
            assert_eq!(this.doc.body_text(), "あかいう", "日付だけが戻らない");
        });
    }

    /// 筆は道具を戻した後でも Ctrl+Z で戻る
    #[gpui::test]
    fn ink_undoes_after_the_tool_is_put_away(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "本文");
        w.update(cx, |this, _| {
            this.tool = Some(0);
            this.ink_cur = Some(typeset::Stroke { page: 0, highlighter: false, points: vec![(10.0, 10.0), (20.0, 20.0)] });
            this.ink_end();
            assert_eq!(this.doc.ink.len(), 1, "筆が入らない");
            this.ink_cur = Some(typeset::Stroke { page: 0, highlighter: false, points: vec![(30.0, 10.0), (40.0, 20.0)] });
            this.ink_end();
            assert_eq!(this.doc.ink.len(), 2);
            this.tool = None; // Esc で道具を戻した
            this.undo_step();
            assert_eq!(this.doc.ink.len(), 1, "道具を戻した後に筆が戻らない");
            this.undo_step();
            assert!(this.doc.ink.is_empty(), "2筆目が戻らない");
            this.redo_step();
            assert_eq!(this.doc.ink.len(), 1, "やり直しが効かない");
        });
    }

    /// Ctrl+= / Ctrl+- は画面の文字の大きさ(紙は変わらない)
    #[gpui::test]
    fn ui_text_size_changes_from_the_command(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "本文");
        w.update(cx, |this, cx| {
            let keep = this.ui_scale;
            this.ui_scale = 1.0;
            let zoom = this.zoom;
            this.run_cmd("ui-bigger", cx);
            assert!(this.ui_scale > 1.0, "大きくならない");
            assert_eq!(this.zoom, zoom, "紙の倍率が変わった");
            this.run_cmd("ui-smaller", cx);
            assert_eq!(this.ui_scale, 1.0, "元に戻らない");
            this.ui_scale = keep;
        });
    }

    /// The status bar for merging names the operation that was applied.
    #[gpui::test]
    fn merging_shapes_names_the_operation(cx: &mut gpui::TestAppContext) {
        let w = open(cx, "本文");
        let box_h = |x: f32| typeset::DocShape {
            page: 0, x_mm: x, y_mm: 60.0, w_mm: 40.0, h_mm: 25.0,
            look: book::SheetShape { kind: "rect".into(), ..Default::default() },
            z: 0, boxed: None };
        w.update(cx, |this, cx| {
            this.doc.shapes = vec![box_h(25.0), box_h(45.0)];
            this.shape_sel = Some(0);
            // Each press cycles through union, intersect and subtract. The status bar
            // names the one that was applied.
            this.run_cmd("shapes-merge", cx);
            assert_eq!(this.status.to_string(), ui::tf!("done_turned_into_outline", ui::t!("union")));
            this.doc.shapes = vec![box_h(25.0), box_h(45.0)];
            this.shape_sel = Some(0);
            this.run_cmd("shapes-merge", cx);
            assert_eq!(this.status.to_string(), ui::tf!("done_turned_into_outline", ui::t!("intersect")));
        });
    }

    /// 壊れたまま拾って開く: docx から段落の字を拾い、読み取り専用で道を持たない
    #[test]
    fn salvage_picks_paragraph_text_out_of_a_docx() {
        let d = Document::plain("甲\n乙 & 丙");
        let mut buf = Vec::new();
        ooxml::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        assert_eq!(crate::filepage::salvage_text(&buf), ["甲", "乙 & 丙"]);
        // 途中で切れた zip でも、document.xml が読めなければ空(黙って嘘を作らない)
        assert!(crate::filepage::salvage_text(&buf[..buf.len() / 2]).is_empty());
        // 文字のファイルは行を拾う
        assert_eq!(crate::filepage::salvage_text("一\n\n二\n".as_bytes()), ["一", "二"]);
    }

    #[gpui::test]
    fn salvage_open_is_read_only_and_has_no_path(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-salvage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("壊れた.docx");
        let d = Document::plain("拾う字");
        let mut buf = Vec::new();
        ooxml::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        // 後ろを欠いて壊す
        std::fs::write(&p, &buf[..buf.len() - 40]).unwrap();
        let w = open(cx, "");
        w.update(cx, |this, _| {
            this.salvage_open(&p);
            assert_eq!(this.doc.body_text(), "拾う字", "字を拾えない: {}", this.status);
            assert_eq!(this.doc.protection.as_deref(), Some("readOnly"), "読み取り専用でない");
            assert!(this.path.is_none(), "元のファイルの道を持っている");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 挿入タブの Python の絵(グラフ)。描く所は Python なので、
/// ここでは指図の組み立てと欄の開き方だけを見る
#[cfg(test)]
mod python_picture_tests {
    use crate::*;

    fn table(rows: &[&[&str]]) -> typeset::Table {
        let cell = |s: &str| typeset::Cellbox {
            paragraphs: vec![typeset::Paragraph {
                runs: vec![typeset::Run {
                    text: s.into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        typeset::Table {
            col_mm: vec![],
            rows: rows.iter().map(|r| r.iter().map(|c| cell(c)).collect()).collect(),
            ..Default::default()
        }
    }

    /// 1列目が項目名、2列目からが系列。先頭行が字なら系列名。数の無い表は断る
    #[test]
    fn a_table_becomes_a_chart_spec() {
        let t = table(&[&["月", "売上", "経費"], &["4月", "1,200", "800"], &["5月", "1500", ""]]);
        let spec = crate::cmds::chart_spec(&t, "", "/tmp/out.png").expect("指図ができない");
        assert!(spec.contains(r#""labels":["4月","5月"]"#), "{spec}");
        assert!(spec.contains(r#"{"name":"売上","values":[1200,1500]}"#), "{spec}");
        assert!(spec.contains(r#"{"name":"経費","values":[800,null]}"#), "{spec}");
        assert!(spec.contains(r#""kind":"bar""#));
        // 見出し行が無ければ、1行目から値
        let t2 = table(&[&["甲", "1"], &["乙", "2"]]);
        let spec2 = crate::cmds::chart_spec(&t2, "", "o.png").unwrap();
        assert!(spec2.contains(r#""labels":["甲","乙"]"#), "{spec2}");
        assert!(spec2.contains(r#"{"name":"","values":[1,2]}"#), "{spec2}");
        // 数が無い・1列しか無い表は None
        assert!(crate::cmds::chart_spec(&table(&[&["a", "b"], &["c", "d"]]), "", "o").is_none());
        assert!(crate::cmds::chart_spec(&table(&[&["a"], &["1"]]), "", "o").is_none());
    }

    /// 表の外でグラフを押しても Python は走らない。数の無い表ではそう言う
    #[gpui::test]
    fn a_chart_needs_numbers_in_the_table(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.native = false;
            let mut d = Document::plain("本文");
            d.blocks.push(typeset::Block::Table(table(&[&["a", "b"], &["c", "d"]])));
            this.set_doc(d);
            this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
            this.run_cmd("inschart", cx);
            assert_eq!(this.status.to_string(), ui::t!("table_has_no_numbers"));
        });
    }
}

mod fill_field_tests {
    use crate::*;

    /// **名前の付いた記入欄に、受け口(rpc)から入れる**(2026-09-02)。
    /// `fill_one` は本文の `{{名前}}` の穴で、記入欄には効かなかった。
    /// MCP の `doc_fill` はこれで記入欄も埋める
    ///
    /// 受け口は Windows では作りません(`mod rpc` ごと `#[cfg(unix)]`)。
    /// **呼ぶ試験にも同じ旗が要ります** — 付けないと、この機械では緑のまま
    /// Windows の CI だけが赤くなります(2026-09-04)
    #[cfg(unix)]
    #[gpui::test]
    fn the_rpc_fills_a_named_field(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(Document::plain("氏名: "));
            this.ed.move_to(this.ed.text().len(), false);
            this.insert_sdt(typeset::SdtKind::Text, vec![]);
            for p in this.doc.paragraphs_mut() {
                for r in &mut p.runs {
                    if let Some(s) = r.fmt.sdt.as_deref_mut() {
                        s.tag = "name".into();
                    }
                }
            }
            let r = crate::rpc::handle(this, r#"{"cmd":"fill_field","name":"name","value":"山田"}"#);
            assert!(r.contains("\"filled\":1"), "入らない: {r}");
            assert!(this.doc.body_text().contains("山田"), "本文に無い: {}", this.doc.body_text());
            assert!(this.ed.text().contains("山田"), "画面の字に無い");
            assert!(this.dirty);
            let r = crate::rpc::handle(this, r#"{"cmd":"fill_field","name":"nai","value":"x"}"#);
            assert!(r.contains("見つかりません"), "無い名前を断らない: {r}");
        });
    }
}

/// **図形の複数選択と、図形の一覧**(2026-09-02)。
#[cfg(test)]
mod shape_pick_tests {
    use crate::*;

    fn box_h(x: f32, y: f32) -> typeset::DocShape {
        typeset::DocShape {
            page: 0,
            x_mm: x,
            y_mm: y,
            w_mm: 40.0,
            h_mm: 25.0,
            look: book::SheetShape {
                kind: "rect".into(),
                fill: Some("DDE7F0".into()),
                line: Some("2E5A87".into()),
                line_w: 1.5,
                alpha: 1.0,
                ..Default::default()
            },
            z: 0, boxed: None }
    }

    /// 図形の真ん中を押したときの、編集領域の px(`click_at` の逆算)
    fn inner_xml(w: &Writer, i: usize) -> (f32, f32) {
        let sp = &w.doc.shapes[i];
        let pxmm = PX_PER_MM * w.zoom;
        (
            28.0 + (sp.x_mm + sp.w_mm / 2.0) * pxmm,
            14.0 + (sp.y_mm + sp.h_mm / 2.0 - w.scroll_mm) * pxmm,
        )
    }

    /// **Ctrl+クリックで図形を足す・外す。** 配置・グループ化・結合は
    /// 選んだ図形だけを相手にし、選んでいない図形には触りません。
    #[gpui::test]
    fn ctrl_click_picks_shapes_and_the_layout_buttons_use_only_them(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.doc.shapes = vec![box_h(25.0, 60.0), box_h(80.0, 60.0), box_h(50.0, 120.0)];
            // 普通のクリック: 1つだけ
            let (x, y) = inner_xml(this, 0);
            this.click_at_ctrl(x, y, false, false);
            assert_eq!(this.shape_sel, Some(0));
            assert_eq!(this.shape_pick, vec![0]);
            // Ctrl+クリックで足す
            let (x, y) = inner_xml(this, 1);
            this.click_at_ctrl(x, y, false, true);
            assert_eq!(this.shape_pick, vec![0, 1], "足せていない");
            assert_eq!(this.shape_sel, Some(1), "最後に押した図形が主になっていない");
            assert!(this.shape_drag.is_none(), "Ctrl+クリックでつまんでしまう");
            assert!(this.status.contains("2"), "状態行が数を言わない: {}", this.status);
            // 配置(左)は選んだ2つだけ
            this.run_cmd("img-align", cx);
            this.choose_list("img-align", "left", cx);
            assert_eq!(this.doc.shapes[1].x_mm, 25.0, "選んだ図形が揃っていない");
            assert_eq!(this.doc.shapes[2].x_mm, 50.0, "選んでいない図形が動いた");
            // グループ化も選んだ2つだけ
            this.run_cmd("img-group", cx);
            let g = this.doc.shapes[0].look.group;
            assert_ne!(g, 0);
            assert_eq!(this.doc.shapes[1].look.group, g);
            assert_eq!(this.doc.shapes[2].look.group, 0, "選んでいない図形が束ねられた");
            this.run_cmd("img-group", cx);
            assert_eq!(this.doc.shapes[0].look.group, 0, "解けていない");
            // Ctrl+クリックで外す
            let (x, y) = inner_xml(this, 1);
            this.click_at_ctrl(x, y, false, true);
            assert_eq!(this.shape_pick, vec![0], "外せていない");
            assert_eq!(this.shape_sel, Some(0));
            // 図形の外を押すと全部外れる
            this.click_at_ctrl(28.0 + 150.0 * PX_PER_MM, 14.0 + 200.0 * PX_PER_MM, false, false);
            assert!(this.shape_pick.is_empty());
            assert_eq!(this.shape_sel, None);
        });
        // 結合は先に選んだ2つ。3つ目は残る
        w.update(cx, |this, cx| {
            // 0(25〜65)と重ねる。ただし真ん中は互いの外に置く(押す所が
            // 重なると、後ろの図形が先に当たります)
            this.doc.shapes[1].x_mm = 55.0;
            let (x, y) = inner_xml(this, 0);
            this.click_at_ctrl(x, y, false, false);
            let (x, y) = inner_xml(this, 1);
            this.click_at_ctrl(x, y, false, true);
            this.merge_op = 2; // 次は結合
            this.run_cmd("shapes-merge", cx);
            assert_eq!(this.doc.shapes.len(), 2, "結合で1つにならない");
            assert_eq!(this.doc.shapes[0].look.kind, "path");
            assert_eq!(this.doc.shapes[1].x_mm, 50.0, "3つ目の図形が消えた");
            assert_eq!(this.shape_sel, Some(0));
            assert_eq!(this.shape_pick, vec![0]);
        });
        // 1つしか選んでいなければ、前からの動き(同じページの全部)
        w.update(cx, |this, cx| {
            this.doc.shapes = vec![box_h(25.0, 60.0), box_h(80.0, 60.0), box_h(50.0, 120.0)];
            this.shape_pick = vec![0];
            this.shape_sel = Some(0);
            this.run_cmd("img-align", cx);
            this.choose_list("img-align", "left", cx);
            assert!(this.doc.shapes.iter().all(|s| s.x_mm == 25.0), "同じページの全部が揃わない");
        });
    }

    /// **表のセルの字は、押した所に立つ。**
    ///
    /// セルの行の `x_mm` は本文の行と同じく、本文の幅の左端からの距離です
    /// (画面は `pg.left_mm + c.x_mm` に描きます)。当たり判定だけが左余白を
    /// 引いていたので、カーソルは押した所より 19mm 右に立ちました。
    /// 型紙 e22e6b47 は本文のほとんどが 2 列の表の中にあり、字を選べません
    /// (2026-09-23 発注者)。
    #[gpui::test]
    fn a_click_inside_a_table_cell_lands_on_the_letter_under_it(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = typeset::Document::plain("");
            let cell = typeset::Cellbox {
                paragraphs: vec![typeset::Paragraph {
                    runs: vec![typeset::Run {
                        text: "abcdefghij".into(),
                        size_pt: None,
                        font: None,
                        fmt: Default::default(),
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            };
            d.blocks = vec![typeset::Block::Table(typeset::Table {
                col_mm: vec![],
                rows: vec![vec![cell]],
                ..Default::default()
            })];
            this.doc = d;
            this.relayout();
            let line = this
                .page
                .lines
                .iter()
                .find(|l| l.cell.is_some() && !l.cells.is_empty())
                .expect("セルの行が無い")
                .clone();
            let pxmm = crate::PX_PER_MM * this.zoom;
            // 6 文字目の右寄りを押す(画面が描くのと同じ式で px に直す)
            let c = line.cells[5].clone();
            let x = 28.0 + (this.pg.left_mm + c.x_mm + c.w_mm * 0.75) * pxmm;
            let y = 14.0 + (line.y_mm - this.scroll_mm) * pxmm;
            this.click_at(x, y, false);
            assert!(
                matches!(this.target, Target::Cell { .. }),
                "セルの編集に移っていない: {:?}",
                this.target
            );
            assert_eq!(
                this.ed.cursor(),
                6,
                "押した字ではなく {} バイト目に立った",
                this.ed.cursor()
            );
        });
    }

    /// **A click on the lower half of a line in a table cell picks that line**,
    /// not the one below. The hit test took the last line whose baseline was
    /// less than 5.12mm under the click, and 9pt lines are 4.33mm apart, so
    /// a click near the foot of the letters landed a line lower; the
    /// business plan e22e6b47 keeps nearly all its text in such cells
    /// (2026-09-23).
    #[gpui::test]
    fn a_click_on_a_line_in_a_cell_picks_that_line_not_the_next(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            // 9pt text 12.3pt apart, the tip text's pitch in e22e6b47
            let para = |t: &str| typeset::Paragraph {
                runs: vec![typeset::Run { text: t.into(), size_pt: Some(9.0), font: None, fmt: Default::default() }],
                line_pt: Some((12.3, true)),
                ..Default::default()
            };
            // one paragraph that wraps into three lines, as the tip text does
            let cell = typeset::Cellbox {
                paragraphs: vec![para("aaaa aaaa aaaa bbbb bbbb bbbb cccc cccc cccc")],
                ..Default::default()
            };
            let mut d = typeset::Document::plain("");
            d.blocks = vec![typeset::Block::Table(typeset::Table { col_mm: vec![22.0], rows: vec![vec![cell]], ..Default::default() })];
            this.doc = d;
            this.relayout();
            let lines: Vec<typeset::Line> = this.page.lines.iter().filter(|l| l.cell.is_some() && !l.cells.is_empty()).cloned().collect();
            assert!(lines.len() >= 3, "セルの行が 3 行に折り返していない(試験の前提が崩れた): {}", lines.len());
            assert!(lines[1].y_mm - lines[0].y_mm < typeset::LINE_MM * 0.8, "行の間隔が広すぎて試験にならない: {:?}", lines.iter().map(|l| l.y_mm).collect::<Vec<_>>());
            let pxmm = crate::PX_PER_MM * this.zoom;
            for (k, l) in lines.iter().enumerate() {
                let c = &l.cells[1];
                let x = 28.0 + (this.pg.left_mm + c.x_mm + c.w_mm * 0.75) * pxmm;
                // just above where the letters stand
                let y = 14.0 + (l.y_mm + l.dip_mm - 0.3 - this.scroll_mm) * pxmm;
                this.click_at(x, y, false);
                let want = l.byte0 + 2;
                assert_eq!(this.ed.cursor(), want, "{} 行目の字の下を押したのに、別の行に立った", k + 1);
            }
        });
    }

    /// **A drag stays in the cell it started in.** Passing over the cell
    /// beside it (the arrow column of the business plan e22e6b47) switched
    /// the editing to that cell and threw the selection away (2026-09-23).
    #[gpui::test]
    fn a_drag_that_passes_over_another_cell_keeps_its_selection(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let para = |t: &str| typeset::Paragraph {
                runs: vec![typeset::Run { text: t.into(), size_pt: Some(9.0), font: None, fmt: Default::default() }],
                ..Default::default()
            };
            let cell = |t: &str| typeset::Cellbox { paragraphs: vec![para(t)], ..Default::default() };
            let mut d = typeset::Document::plain("");
            d.blocks = vec![typeset::Block::Table(typeset::Table {
                col_mm: vec![12.0, 80.0],
                rows: vec![vec![cell("x"), cell("abcdefghij")]],
                ..Default::default()
            })];
            this.doc = d;
            this.relayout();
            let pxmm = crate::PX_PER_MM * this.zoom;
            let line = this.page.lines.iter().find(|l| l.cell == Some((0, 0, 1)) && !l.cells.is_empty()).expect("2 列目の行が無い").clone();
            let y = 14.0 + (line.y_mm + line.dip_mm - 1.0 - this.scroll_mm) * pxmm;
            // press after "abcdef" in the second cell
            let c = &line.cells[5];
            this.click_at(28.0 + (this.pg.left_mm + c.x_mm + c.w_mm * 0.75) * pxmm, y, false);
            assert!(matches!(this.target, Target::Cell { table: 0, row: 0, col: 1 }), "2 列目の編集に移っていない");
            // drag left, past the start of the text into the first cell
            let left_cell = this.page.cell_boxes.iter().find(|b| b.col == 0).expect("1 列目の箱が無い");
            let x = 28.0 + (this.pg.left_mm + left_cell.x_mm + left_cell.w_mm * 0.5) * pxmm;
            this.click_at(x, y, true);
            assert!(matches!(this.target, Target::Cell { table: 0, row: 0, col: 1 }), "ドラッグの途中で別のセルの編集に移った: {:?}", this.target);
            assert_eq!(this.ed.selection(), 0..6, "選択が行の頭まで伸びていない");
        });
    }

    /// **Letters set closer or wider by the file are drawn one by one** at
    /// the x the layout gave them (`w:spacing`, `w:w`). `Heading 1` of the
    /// business plan e22e6b47 sets its letters 1pt closer, and the screen
    /// drew them as one string at the face's own widths, 17pt wider than
    /// the layout and than the selection (2026-09-23).
    #[test]
    fn letters_with_their_own_spacing_are_drawn_one_by_one() {
        let text_of = |ch: char, x: f32, spacing: f32| typeset::Cell { kern_mm: 0.0,
            ch, x_mm: x, w_mm: 3.0, size_pt: 18.0, off: 0,
            fmt: typeset::CharFormat { spacing_pt: spacing, ..Default::default() },
            font: None,
        };
        let ordinary: Vec<typeset::Cell> = (0..4).map(|k| text_of('a', k as f32 * 3.0, 0.0)).collect();
        assert_eq!(crate::view::run_end(&ordinary, 0), 4, "ふつうの字を 1 本にまとめていない");
        let squeezed: Vec<typeset::Cell> = (0..4).map(|k| text_of('a', k as f32 * 3.0, -1.0)).collect();
        assert_eq!(crate::view::run_end(&squeezed, 0), 1, "字間を詰めた字を 1 本にまとめた");
    }

    /// **A drag from a heading into the table below selects across them**,
    /// in reading order, and copies both texts. The body and each cell are
    /// edited as separate texts, so such a drag selected the heading alone
    /// in the business plan e22e6b47 (2026-09-23).
    #[gpui::test]
    fn a_drag_from_the_body_into_a_cell_selects_across_them(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let para = |t: &str| typeset::Paragraph {
                runs: vec![typeset::Run { text: t.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
                ..Default::default()
            };
            let mut d = typeset::Document::plain("Heading");
            d.blocks.push(typeset::Block::Table(typeset::Table {
                col_mm: vec![],
                rows: vec![vec![typeset::Cellbox { paragraphs: vec![para("Tip text here")], ..Default::default() }]],
                ..Default::default()
            }));
            this.doc = d;
            // the editor holds the body text, and a relayout writes it back
            this.ed = Editor::new("Heading");
            this.relayout();
            let pxmm = crate::PX_PER_MM * this.zoom;
            let px_of = |l: &typeset::Line, k: usize, this: &Writer| {
                let c = &l.cells[k];
                (
                    28.0 + (this.pg.left_mm + c.x_mm + c.w_mm * 0.25) * pxmm,
                    14.0 + (l.y_mm + l.dip_mm - 1.0 - this.scroll_mm) * pxmm,
                )
            };
            let heading = this.page.lines.iter().find(|l| l.from_body && !l.cells.is_empty()).unwrap().clone();
            let tip = this.page.lines.iter().find(|l| l.cell.is_some() && !l.cells.is_empty()).unwrap().clone();
            // press before "Heading", as the mouse handler does
            let (x, y) = px_of(&heading, 0, this);
            this.click_at(x, y, false);
            let a = this.caret_point();
            assert_eq!(a, TextPoint { cell: None, byte: 0 }, "見出しの頭に立っていない");
            // drag into the cell, before "here"
            let (x, y) = px_of(&tip, 9, this);
            let b = this.ten_at(x, y).expect("セルの中の点が引けない");
            assert_eq!(b.cell, Some((0, 0, 0)), "セルの中を指していない");
            this.extent = Some((a, b));
            // Word's way: the table part is the whole row
            let h = this.range_of().expect("範囲が出ない");
            assert_eq!(h.rows, vec![(0, 0, 0)], "表の行ごとの選択になっていない: {h:?}");
            assert_eq!(h.body, 0..7, "本文の範囲が違う: {h:?}");
            assert_eq!(this.extent_text(), "Heading\nTip text here", "コピーする文字が違う");
            // dragged the other way, the same selection
            this.extent = Some((b, a));
            assert_eq!(this.extent_text(), "Heading\nTip text here");
        });
    }

    /// The title of a table is drawn above it. It is not text of the document, so a click on it
    /// leaves the caret where it was, and the cells and the lines after the table are mapped as
    /// they were.
    #[gpui::test]
    fn the_title_of_a_table_takes_no_caret_and_moves_no_cell(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let para = |t: &str| typeset::Paragraph {
                runs: vec![typeset::Run { text: t.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
                ..Default::default()
            };
            let mut d = Document::plain("before");
            d.blocks.push(typeset::Block::Table(typeset::Table {
                col_mm: vec![],
                title: Some("Sales".into()),
                rows: vec![vec![typeset::Cellbox { paragraphs: vec![para("alpha beta")], ..Default::default() }]],
                ..Default::default()
            }));
            d.blocks.push(typeset::Block::Para(para("after")));
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.lay();
            let pxmm = PX_PER_MM * this.zoom;
            let title = this.page.lines.iter().find(|l| l.text() == "Sales").expect("the title is drawn").clone();
            assert!(!title.from_body && title.cell.is_none());
            let cell = this.page.lines.iter().find(|l| l.cell == Some((0, 0, 0)) && !l.cells.is_empty()).expect("the cell's line").clone();
            assert!(title.y_mm < cell.y_mm);
            let at = |l: &typeset::Line, k: usize, this: &Writer| {
                let c = &l.cells[k];
                (28.0 + (this.pg.left_mm + c.x_mm + c.w_mm * 0.25) * pxmm, 14.0 + (l.y_mm + l.dip_mm - 1.0 - this.scroll_mm) * pxmm)
            };
            // a click on the cell still puts the caret in the first cell
            let (x, y) = at(&cell, 6, this);
            this.click_at(x, y, false);
            let before = this.caret_point();
            assert_eq!(before.cell, Some((0, 0, 0)), "the cell moved");
            assert_eq!(before.byte, 6);
            // a click on the title does not panic, does not edit and does not enter a cell
            let (x, y) = at(&title, 1, this);
            this.click_at(x, y, false);
            // (the caret goes to the nearest line of the text, as for a click on any line that is not text)
            assert_eq!(this.caret_point().cell, None);
            assert_eq!(this.ed.text(), "before\nafter", "the text changed");
            // the line after the table is the second paragraph of the text
            let after = this.page.lines.iter().find(|l| l.from_body && l.text() == "after").expect("the line after the table").clone();
            assert_eq!(after.byte0, "before\n".len());
        });
    }

    /// **A drag from one heading to the next takes the table between them**
    /// (2026-09-23). Both ends are in the body, and the plain body selection
    /// passed over the table.
    #[gpui::test]
    fn a_drag_between_two_body_lines_takes_the_table_between(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let para = |t: &str| typeset::Paragraph {
                runs: vec![typeset::Run { text: t.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
                ..Default::default()
            };
            let mut d = typeset::Document::plain("");
            d.blocks = vec![
                typeset::Block::Para(para("First")),
                typeset::Block::Table(typeset::Table {
                    col_mm: vec![],
                    rows: vec![vec![typeset::Cellbox { paragraphs: vec![para("Inside")], ..Default::default() }]],
                    ..Default::default()
                }),
                typeset::Block::Para(para("Second")),
            ];
            this.doc = d;
            this.ed = Editor::new("First\nSecond");
            this.relayout();
            let a = TextPoint { cell: None, byte: 0 };
            let b = TextPoint { cell: None, byte: "First\nSecond".len() };
            this.extent = Some((a, b));
            assert!(this.extent_is_mixed(), "間の表を見ていない");
            assert_eq!(this.extent_text(), "First\nInside\nSecond", "間の表の字がコピーに入らない");
            // within one text with nothing between, the plain selection is kept
            this.extent = Some((a, TextPoint { cell: None, byte: 3 }));
            assert!(!this.extent_is_mixed(), "1 つの文の中の選択をまたがる選択にした");
        });
    }

    fn table_of(rows: &[&[&str]]) -> typeset::Table {
        let para = |t: &str| typeset::Paragraph {
            runs: vec![typeset::Run { text: t.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
            ..Default::default()
        };
        typeset::Table {
            col_mm: vec![],
            rows: rows
                .iter()
                .map(|r| r.iter().map(|t| typeset::Cellbox { paragraphs: vec![para(t)], ..Default::default() }).collect())
                .collect(),
            ..Default::default()
        }
    }

    fn put_document(this: &mut Writer, blocks: Vec<typeset::Block>) {
        let main_text: Vec<String> = blocks
            .iter()
            .filter_map(|b| match b {
                typeset::Block::Para(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>()),
                _ => None,
            })
            .collect();
        let mut d = typeset::Document::plain("");
        d.blocks = blocks;
        this.doc = d;
        this.ed = Editor::new(&main_text.join("\n"));
        this.relayout();
    }

    fn para_h_mm(t: &str) -> typeset::Block {
        typeset::Block::Para(typeset::Paragraph {
            runs: vec![typeset::Run { text: t.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
            ..Default::default()
        })
    }

    /// **Deleting a selection across the body and a table, the way Word
    /// does** (2026-09-23): a table it passes over goes whole, and the body
    /// text between its ends goes; one step of Undo brings it back.
    #[gpui::test]
    fn deleting_across_a_table_takes_the_table_and_the_text(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            put_document(this, vec![para_h_mm("First"), typeset::Block::Table(table_of(&[&["Inside"]])), para_h_mm("Second")]);
            this.extent = Some((TextPoint { cell: None, byte: 2 }, TextPoint { cell: None, byte: "First\nSec".len() }));
            this.extent_clear();
            assert_eq!(this.doc.tables().count(), 0, "間の表が残った");
            // The paragraph before the table and the one after it stay two (Euro-Office)
            assert_eq!(this.doc.body_text(), "Fi\nond", "the selected text did not go");
            assert_eq!(this.ed.cursor(), 2, "カーソルが選択の頭に立っていない");
            this.undo_step();
            assert_eq!(this.doc.tables().count(), 1, "取り消しで表が戻らない");
            assert_eq!(this.doc.body_text(), "First\nSecond", "取り消しで本文が戻らない");
        });
    }

    /// BackSpace and Cut on a block of cells remove the cells, the way
    /// Euro-Office does: the table, rows, columns, or cells with the rest of
    /// the row moved left
    #[gpui::test]
    fn backspace_on_a_block_of_cells_removes_the_cells(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let grid = |this: &Writer| -> Vec<Vec<String>> {
                this.doc.tables().flat_map(|t| t.rows.iter())
                    .map(|r| r.iter().filter(|c| c.row_pad.is_none()).map(crate::util::cell_text).collect())
                    .collect()
            };
            let cases: [((usize, usize), (usize, usize), &[&[&str]]); 4] = [
                ((0, 0), (2, 2), &[]),
                ((1, 0), (1, 2), &[&["a", "b", "c"], &["g", "h", "i"]]),
                ((0, 1), (2, 1), &[&["a", "c"], &["d", "f"], &["g", "i"]]),
                ((0, 0), (1, 1), &[&["c"], &["f"], &["g", "h", "i"]]),
            ];
            for (from, to, left) in cases {
                let t = table_of(&[&["a", "b", "c"], &["d", "e", "f"], &["g", "h", "i"]]);
                put_document(this, vec![para_h_mm("Head"), typeset::Block::Table(t), para_h_mm("Tail")]);
                this.extent = Some((TextPoint { cell: Some((0, from.0, from.1)), byte: 0 }, TextPoint { cell: Some((0, to.0, to.1)), byte: 1 }));
                this.extent_remove();
                assert_eq!(grid(this), left, "{from:?} to {to:?}");
                assert_eq!(this.doc.body_text(), "Head\nTail");
                // the empty grid columns are saved as w:gridAfter and read back
                let mut bytes = std::io::Cursor::new(Vec::new());
                ooxml::write(&this.doc, &mut bytes).unwrap();
                bytes.set_position(0);
                let back = ooxml::read(bytes).unwrap().0;
                let texts: Vec<Vec<String>> = back.tables().flat_map(|t| t.rows.iter())
                    .map(|r| r.iter().filter(|c| c.row_pad.is_none()).map(crate::util::cell_text).collect())
                    .collect();
                assert_eq!(texts, left, "after a save: {from:?} to {to:?}");
                this.undo_step();
                assert_eq!(grid(this), vec![vec!["a", "b", "c"], vec!["d", "e", "f"], vec!["g", "h", "i"]]);
            }
        });
    }

    /// Typing over a block of cells replaces the first cell's content only
    /// (Euro-Office); the text does not go to the start of the body
    #[gpui::test]
    fn typing_over_a_block_of_cells_replaces_the_first_cell(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            put_document(this, vec![para_h_mm("Head"), typeset::Block::Table(table_of(&[&["a1", "b1"], &["a2", "b2"]])), para_h_mm("Tail")]);
            this.extent = Some((TextPoint { cell: Some((0, 0, 0)), byte: 1 }, TextPoint { cell: Some((0, 1, 1)), byte: 1 }));
            this.extent_turn();
            this.editor().insert("Z");
            this.on_edited();
            this.flush_target();
            let t = this.doc.tables().next().unwrap();
            let texts: Vec<Vec<String>> = t.rows.iter().map(|r| r.iter().map(crate::util::cell_text).collect()).collect();
            assert_eq!(texts, vec![vec!["Z", "b1"], vec!["a2", "b2"]]);
            assert_eq!(this.doc.body_text(), "Head\nTail");
        });
    }

    /// Backspace after a table does not join the paragraphs over the table; Delete before it
    /// takes the paragraph into the first cell; an empty paragraph there goes
    #[gpui::test]
    fn the_paragraphs_around_a_table_are_not_joined(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let kinds = |this: &Writer| -> String {
                this.doc.blocks.iter().map(|b| match b {
                    typeset::Block::Para(p) => format!("[{}]", p.runs.iter().map(|r| r.text.as_str()).collect::<String>()),
                    typeset::Block::Table(_) => "T".to_string(),
                }).collect()
            };
            put_document(this, vec![para_h_mm("Head"), typeset::Block::Table(table_of(&[&["a"]])), para_h_mm("Tail")]);
            this.ed.move_to(5, false);
            assert!(this.join_over_table(false));
            // Delete takes the paragraph before the table into the first cell
            this.retarget_fresh(Target::Body);
            this.ed.move_to(4, false);
            assert!(this.join_over_table(true));
            assert_eq!(kinds(this), "T[Tail]");
            assert_eq!(crate::util::cell_text(&this.doc.tables().next().unwrap().rows[0][0]), "Heada");
            put_document(this, vec![para_h_mm(""), typeset::Block::Table(table_of(&[&["a"]])), para_h_mm(""), para_h_mm("Tail")]);
            this.retarget_fresh(Target::Body);
            this.ed.move_to(0, false);
            assert!(this.join_over_table(true));
            assert_eq!(kinds(this), "T[][Tail]");
            this.ed.move_to(0, false);
            assert!(this.join_over_table(false));
            assert_eq!(kinds(this), "T[Tail]");
        });
    }

    /// Stopping inside a table takes its rows up to that one, and a merged
    /// cell that began in a row going away starts in the first row that stays
    /// (`w:vMerge`, ECMA-376 17.4.85).
    #[gpui::test]
    fn deleting_into_a_table_takes_the_rows_up_to_the_one_it_stops_in(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut t = table_of(&[&["a1", "b1"], &["a2", "b2"], &["a3", "b3"]]);
            t.rows[0][0].v_merge = typeset::VMerge::Start;
            t.rows[1][0].v_merge = typeset::VMerge::Continue;
            t.rows[2][0].v_merge = typeset::VMerge::Continue;
            put_document(this, vec![para_h_mm("Head"), typeset::Block::Table(t), para_h_mm("Tail")]);
            this.extent = Some((TextPoint { cell: None, byte: 2 }, TextPoint { cell: Some((0, 0, 1)), byte: 1 }));
            let h = this.range_of().expect("範囲が出ない");
            assert_eq!((h.body.clone(), h.rows.clone()), (2..4, vec![(0, 0, 0)]), "範囲が違う: {h:?}");
            this.extent_clear();
            let t = this.doc.tables().next().expect("表ごと消えた");
            assert_eq!(t.rows.len(), 2, "止まった行までが消えていない");
            assert_eq!(t.rows[0][0].v_merge, typeset::VMerge::Start, "結合の始まりが消えたままになった");
            assert_eq!(t.rows[1][0].v_merge, typeset::VMerge::Continue);
            assert_eq!(this.doc.body_text(), "He\nTail", "本文の範囲が違う");
        });
    }

    /// Both ends in one table: the block of cells between them, emptied by
    /// Delete (the rows stay, and each cell keeps its one paragraph, which
    /// `w:tc` needs, ECMA-376 17.4.66 / CT_Tc)
    #[gpui::test]
    fn a_selection_inside_one_table_is_a_block_of_cells(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            put_document(this, vec![para_h_mm("Head"), typeset::Block::Table(table_of(&[&["a1", "b1", "c1"], &["a2", "b2", "c2"]])), para_h_mm("Tail")]);
            this.extent = Some((TextPoint { cell: Some((0, 0, 1)), byte: 1 }, TextPoint { cell: Some((0, 1, 2)), byte: 0 }));
            assert!(this.extent_is_mixed(), "セルをまたぐ選択にならない");
            assert_eq!(this.extent_text(), "b1\tc1\nb2\tc2", "コピーする文字が違う");
            this.extent_clear();
            let t = this.doc.tables().next().unwrap();
            let text_of: Vec<Vec<String>> = t.rows.iter().map(|r| r.iter().map(crate::util::cell_text).collect()).collect();
            assert_eq!(text_of, vec![vec!["a1", "", ""], vec!["a2", "", ""]], "選んだセルだけが空になっていない");
            assert!(t.rows.iter().flatten().all(|c| c.paragraphs.len() == 1), "空にしたセルに段落が 1 つ残っていない");
            assert_eq!(this.doc.body_text(), "Head\nTail", "本文まで消えた");
        });
    }

    /// **図形の一覧は分類7つ → 形の2段。** 表の画面と同じ並びで、
    /// どの形も Python のスクリプトが名前を知っています。
    #[gpui::test]
    fn the_shape_list_has_seven_categories_and_python_knows_every_shape(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.run_cmd("insshape", cx);
            assert_eq!(this.open_list, Some("insshape"), "分類の一覧が開かない");
            let cats = this.list_items("insshape");
            assert_eq!(cats.len(), 7, "分類は7つ");
            assert_eq!(cats[0].0, "basic_shapes");
            this.choose_list("insshape", "flowchart", cx);
            assert_eq!(this.open_list, Some("insshape-2"), "形の一覧が開かない");
            assert_eq!(this.list_cat, "flowchart");
            assert_eq!(this.list_items("insshape-2").len(), 6, "フローチャートは6つ");
            // もう一度押すと分類からやり直し
            this.run_cmd("insshape", cx);
            assert_eq!(this.open_list, Some("insshape"));
            // 全部の形を Python が知っている(知らない名前は四角に落ちる)
            let mut seen = std::collections::BTreeSet::new();
            let mut n = 0;
            for c in crate::keys::SHAPE_CATS {
                for (k, _) in crate::keys::shape_gallery(c) {
                    let (kind, _) = crate::keys::shape_kind(k);
                    assert!(kind != "rect" || k == "rectangle", "{k} が四角に落ちる");
                    assert!(
                        pyrun::SHAPE_PY.contains(&format!("\"{kind}\"")),
                        "SHAPE_PY が {kind} を知らない"
                    );
                    assert!(seen.insert(k), "鍵「{k}」が二度出る");
                    n += 1;
                }
            }
            assert!(n >= 30, "一覧が痩せている({n} 個)");
            let spec = crate::keys::shape_spec("star5", "/tmp/a\"b.png");
            assert_eq!(spec, "{\"kind\":\"star5\",\"out\":\"/tmp/a\\\"b.png\"}");
        });
    }

    /// **The screen's pages are the PDF's pages** (docs/design/display-as-picture.ja.adoc,
    /// step 1). A docx opened on the screen keeps what its pages are made
    /// from, and the pages made from it carry the same text at the same
    /// places, and the same pictures, as the pages the PDF is written from
    #[gpui::test]
    fn the_screens_pages_are_the_pdfs_pages(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx");
            let bytes = std::fs::read(&path).expect("the sample report");
            let (doc, _) = ooxml::read(std::io::Cursor::new(bytes)).expect("reads");
            this.pg = doc.page.unwrap_or_default();
            this.set_doc(doc.clone());
            this.native = false;
            this.adopt_font();
            this.relayout_keep();
            let src = this.page_src.as_ref().expect("the layout keeps its page source");
            let screen = paper::page_leaves(src).expect("screen pages");
            let print = paper::doc_pages(&doc, None).expect("print pages").leaves;
            assert_eq!(screen.len(), print.len(), "page count");
            for (k, (a, b)) in screen.iter().zip(&print).enumerate() {
                let words = |l: &paper::pdfw::Leaf| -> Vec<(String, i32, i32)> {
                    l.pieces
                        .iter()
                        .map(|p| (p.text.clone(), (p.x_mm * 10.0).round() as i32, (p.y_mm * 10.0).round() as i32))
                        .collect()
                };
                assert_eq!(words(a), words(b), "page {k}: text or its place differs");
                assert_eq!(a.images.len(), b.images.len(), "page {k}: pictures");
            }
        });
    }

    /// **Each stacked page keeps its own left margin** for the caret and
    /// for clicks, as the page pictures (the print leaves) do.
    ///
    /// The JST plan's sections have different margins. The caret, the
    /// selection and the click all counted from `pg.left_mm`, the last
    /// section's, and stood 4.5mm apart from the text of the first page
    /// (2026-09-27).
    #[gpui::test]
    fn the_caret_counts_from_its_own_pages_margin(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut first = typeset::PageSetup::default();
            first.left_mm = 30.0;
            first.right_mm = 30.0;
            let mut last = typeset::PageSetup::default();
            last.left_mm = 15.0;
            last.right_mm = 15.0;
            let mut d = typeset::Document::plain("first page\nsecond page");
            if let Some(typeset::Block::Para(p)) = d.blocks.first_mut() {
                p.sect = Some(typeset::SectionBreak { raw: String::new(), page: first, continuous: false, hf: Default::default() });
            }
            d.page = Some(last);
            this.pg = last;
            this.set_doc(d.clone());
            this.native = false;
            this.adopt_font();
            this.relayout_keep();
            let print = paper::doc_pages(&d, None).expect("print pages").leaves;
            assert!(print.len() >= 2, "one page only");
            for (k, byte) in [(0usize, 0usize), (1, "first page\n".len())] {
                this.ed.move_to(byte, false);
                let (x, _, _) = this.caret_xy();
                let want = print[k].pieces.first().expect("text on the page").x_mm;
                assert!((x - want).abs() < 0.2, "page {k}: the caret at {x}, the text at {want}");
            }
            // Click on the right half of the "c" of "second"
            let line = this
                .page
                .lines
                .iter()
                .find(|l| l.from_body && l.byte0 == "first page\n".len())
                .expect("the second page's line")
                .clone();
            let pxmm = crate::PX_PER_MM * this.zoom;
            let c = line.cells[2].clone();
            let x = 28.0 + (print[1].pieces[0].x_mm + c.x_mm - line.cells[0].x_mm + c.w_mm * 0.75) * pxmm;
            let y = 14.0 + (line.y_mm - this.scroll_mm) * pxmm;
            this.click_at(x, y, false);
            assert_eq!(this.ed.cursor(), "first page\nsec".len(), "the click went to another letter");
        });
    }

    /// **The PDF button writes the pages the screen shows** (step 4), which
    /// for a docx are the print's pages: the file is the one
    /// `paper::doc_to_pdf` writes
    #[gpui::test]
    fn the_pdf_button_writes_the_screens_pages(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx");
            let bytes = std::fs::read(&path).expect("the sample report");
            let (doc, _) = ooxml::read(std::io::Cursor::new(bytes)).expect("reads");
            this.pg = doc.page.unwrap_or_default();
            this.set_doc(doc.clone());
            this.native = false;
            this.adopt_font();
            this.relayout_keep();
            let dir = std::env::temp_dir().join(format!("ow-pdf-button-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let out = dir.join("a.pdf");
            this.write_pdf(&out);
            let got = std::fs::read(&out).expect("the PDF is written");
            let mut want = Vec::new();
            paper::doc_to_pdf(&doc, None, &mut want).expect("print");
            let _ = std::fs::remove_dir_all(&dir);
            assert_eq!(got.len(), want.len(), "the PDF differs from the print's");
            assert!(got == want, "the PDF differs from the print's");
        });
    }

    /// **An .adoc opens as its text beside its pages, and saving writes
    /// the text back byte for byte** (src/code.rs). The text is what the
    /// author wrote: a comment, spaces and the order of the lines stay,
    /// which writing the document back from its meaning would change
    #[gpui::test]
    fn an_adoc_is_edited_as_its_text(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("ow-code-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("a.adoc");
            let text = "= 申請書\n:author: 山田\n\n// 下書き\n== 目的\n\n本文です。  二つの空白。\n\n|===\n|氏名 |山田\n|===\n";
            std::fs::write(&src, text).unwrap();
            this.code_open = true;
            this.open(src.clone());
            assert!(this.code.is_some(), "not the split view: {}", this.status);
            assert!(!this.native);
            assert!(!this.sheets(), "the text should flow, not sit on pages");
            // A fix in the text, then save: only that line changes
            let fixed = this.doc.body_text().replace("本文です。", "本文を直しました。");
            this.ed = Editor::new(&fixed);
            this.relayout();
            let out = dir.join("b.adoc");
            this.save_to(out.clone());
            assert_eq!(std::fs::read_to_string(&out).unwrap(), text.replace("本文です。", "本文を直しました。"));
            // The pages are those of the text as it is now
            let pv = crate::code::make_pages(this.job_now().expect("parses")).expect("pages");
            assert!(!pv.pages.is_empty());
            let words: String = pv.pages[0].0.pieces.iter().map(|p| p.text.as_str()).collect();
            assert!(words.contains("本文を直しました"), "the pages show the old text: {words}");
            assert!(!words.contains("下書き"), "a comment came out on the page");
            let pdf = dir.join("b.pdf");
            this.write_pdf(&pdf);
            let bytes = std::fs::read(&pdf).expect("the PDF is written");
            assert!(bytes.starts_with(b"%PDF"), "{}", this.status);
            // Opening a docx leaves the split view
            this.open(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"));
            assert!(this.code.is_none());
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **An .adoc opens on its pages unless the setting says "1"; the switch
    /// goes both ways and keeps what was typed** (src/code.rs)
    #[gpui::test]
    fn an_adoc_switches_between_its_pages_and_its_text_keeping_the_edits(cx: &mut gpui::TestAppContext) {
        assert!(!crate::code::code_setting_is_on(None));
        assert!(!crate::code::code_setting_is_on(Some("0")));
        assert!(!crate::code::code_setting_is_on(Some("")));
        assert!(crate::code::code_setting_is_on(Some("1")));
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("ow-code-switch-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("s.adoc");
            std::fs::write(&src, "= 申請書\n\n== 目的\n\n本文です。\n").unwrap();
            // The tests start with the setting off: visual editing
            assert!(!this.code_open);
            this.open(src.clone());
            assert!(this.code.is_none() && this.native, "{}", this.status);
            assert!(this.can_switch_code_view());
            assert!(!this.toggled("code-view"));
            // Type on the page, then go to the text
            this.ed.insert("追記。");
            this.doc.set_body_text(this.ed.text());
            this.dirty = true;
            this.switch_code_view();
            assert!(this.code.is_some() && !this.native, "{}", this.status);
            assert!(this.toggled("code-view"));
            assert!(this.dirty, "the unsaved mark stays");
            assert!(this.ed.text().contains("追記。"), "{}", this.ed.text());
            assert!(this.ed.text().contains("== 目的"), "the text is what saving writes");
            // Edit the text, then go back to the page
            let fixed = this.ed.text().replace("目的", "趣旨");
            this.ed = Editor::new(&fixed);
            this.doc.set_body_text(this.ed.text());
            this.switch_code_view();
            assert!(this.code.is_none() && this.native, "{}", this.status);
            assert!(this.dirty);
            assert!(this.doc.body_text().contains("追記。"));
            assert!(this.doc.body_text().contains("趣旨"), "{}", this.doc.body_text());
            // The choice is the session's: a second file opens as the last view
            this.switch_code_view();
            this.open(src.clone());
            assert!(this.code.is_some(), "the last choice is kept");
            // A docx and a Markdown file have no such view
            this.open(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"));
            assert!(!this.can_switch_code_view());
            this.switch_code_view();
            assert_eq!(this.status.to_string(), ui::t!("code_view_adoc_only"));
            let md = dir.join("m.md");
            std::fs::write(&md, "# 見出し\n\n本文。\n").unwrap();
            this.open(md);
            assert!(!this.can_switch_code_view());
            // The ribbon button and the status bar buttons follow
            let cmd = this.rb_cmd("code-view").expect("the View tab has the button");
            assert!(!this.usable_here(&cmd));
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **The text of an .adoc is still saved as text after going to another
    /// tab and back, after a file that cannot be opened, and after writing
    /// a docx from it** (the 2026-09-29 review). Each of these once left the
    /// view without its split state, and the next save wrote the text
    /// through the AsciiDoc writer: a blank line after every line and the
    /// markings escaped. The file's CR LF and its missing final newline stay
    #[gpui::test]
    fn the_text_of_an_adoc_is_kept_across_tabs_and_failed_opens(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("ow-code-tabs-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let a = dir.join("a.adoc");
            let text = "= 申請書\r\n\r\n== 目的\r\n\r\n**太字**の本文。\r\n\r\n* 一つ目\r\n* 二つ目";
            std::fs::write(&a, text).unwrap();
            this.code_open = true;
            this.open(a.clone());
            assert!(this.code.is_some(), "{}", this.status);
            // Saved as it was: CR LF, no final newline
            this.save_to(a.clone());
            assert_eq!(std::fs::read(&a).unwrap(), text.as_bytes(), "the file changed on saving");
            // The crash backup holds the same text
            assert_eq!(this.adoc_text(), text);
            // A file that cannot be opened leaves the split view in place
            this.open(dir.join("missing.docx"));
            assert!(this.code.is_some(), "a failed open left the split view");
            // Another file in a tab, then back
            this.open_in_tab(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"));
            assert!(this.code.is_none(), "the docx is in the split view");
            this.show_file(0);
            assert!(this.code.is_some(), "the split view did not come back with its tab");
            this.save_to(a.clone());
            assert_eq!(std::fs::read(&a).unwrap(), text.as_bytes(), "going back to the tab broke the text");
            // A docx is written from the document the text makes, and the
            // file being edited stays the .adoc
            let out = dir.join("a.docx");
            this.save_to(out.clone());
            assert_eq!(this.path.as_deref(), Some(a.as_path()));
            assert!(this.code.is_some());
            let (d, _) = ooxml::read(std::io::Cursor::new(std::fs::read(&out).expect("a docx"))).expect("reads");
            let body = d.body_text();
            assert!(body.contains("太字の本文。") && !body.contains("*") && !body.contains("=="), "the docx holds the raw text: {body}");
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **The text of an .adoc takes only what works on text** (the
    /// 2026-09-29 review). A table, a picture or a look put on it would be
    /// dropped on saving, so the buttons, their keys and the block commands
    /// of the socket refuse, and say why
    #[gpui::test]
    fn only_what_works_on_text_works_in_the_code_view(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let dir = std::env::temp_dir().join(format!("ow-code-cmds-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let a = dir.join("a.adoc");
            std::fs::write(&a, "= 題\n\n本文。\n").unwrap();
            this.code_open = true;
            this.open(a.clone());
            assert!(this.code.is_some());
            let before = this.doc.body_text();
            this.run_cmd("instable", cx);
            this.run_cmd("bold", cx);
            assert_eq!(this.doc.tables().count(), 0, "a table went into the text");
            assert_eq!(this.doc.body_text(), before);
            assert_eq!(this.status.to_string(), ui::t!("code_view_not_here"));
            let bold = *ribbon::tabs().iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == "bold").expect("bold");
            assert!(!this.usable_here(&bold), "bold is offered on the text");
            let r = crate::rpc::handle(this, r#"{"cmd":"insert_blocks","at":0,"adoc":"|===\n|a\n|===\n"}"#);
            assert!(r.contains("err"), "a block went into the text: {r}");
            // What works on text still works
            this.run_cmd("selectall", cx);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **Every PDF of the document screen is written by the engine**: an
    /// .adoc edited on its pages and a docx in vertical writing no longer go
    /// through the older writer, which left out shapes and embedded whole
    /// fonts. Only the letters used are embedded
    #[gpui::test]
    fn every_pdf_is_written_by_the_engine(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("ow-pdf-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/writer");
            for src in ["06_書き方の見本.adoc", "02_縦書きの手紙.docx"] {
                this.open(root.join(src));
                assert!(this.code.is_none());
                let out = dir.join(format!("{src}.pdf"));
                this.write_pdf(&out);
                let bytes = std::fs::read(&out).unwrap_or_else(|_| panic!("{src}: no PDF: {}", this.status));
                assert!(bytes.starts_with(b"%PDF"), "{src}");
                // A subset font, not a whole face: the file stays small
                assert!(bytes.len() < 3_000_000, "{src}: {} bytes, a whole face embedded?", bytes.len());
            }
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **A command that changes the page colour lays the pages out again**
    /// (the 2026-09-29 review): the page pictures and the PDF are made from
    /// the last layout, and kept the old colour until something else laid
    /// the document out
    #[gpui::test]
    fn the_page_colour_reaches_the_page_pictures_at_once(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.open(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"));
            assert!(this.page_src.as_ref().is_some_and(|s| s.bg.is_none()));
            this.run_cmd("pagecolor", cx);
            this.palette_pick("sp-pagecolor", ui::palette::Pick::Color("FFF7DC".into()));
            assert!(this.page_src.as_ref().is_some_and(|s| s.bg.is_some()), "the pages kept no colour");
        });
    }

    /// **A docx shown only takes nothing that changes it** (docs/design/
    /// template-merge.ja.adoc, "画面"): typing, the buttons that edit, the
    /// socket's edits and saving are refused with the same message, and
    /// looking, copying and the PDF still work. The file is not touched
    #[gpui::test]
    fn a_docx_shown_only_is_not_changed(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let dir = std::env::temp_dir().join(format!("ow-view-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("r.docx");
            std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"), &src).unwrap();
            let before = std::fs::read(&src).unwrap();
            this.open(src.clone());
            // The tests open docx files for editing; shown only is the setting `docx_view_only = "1"`
            this.view_only = true;
            let text = this.doc.body_text();
            ui::handler::replace(this, None, "字");
            assert_eq!(this.doc.body_text(), text, "typing changed a docx shown only");
            this.run_cmd("bold", cx);
            this.run_cmd("instable", cx);
            assert_eq!(this.doc.tables().count(), sample_tables(), "a table went in");
            assert_eq!(this.status.to_string(), ui::t!("docx_view_only"));
            let r = crate::rpc::handle(this, r#"{"cmd":"set_text","text":"消えた"}"#);
            assert!(r.contains("err") && this.doc.body_text() == text, "the socket changed it: {r}");
            this.save_to(src.clone());
            assert_eq!(std::fs::read(&src).unwrap(), before, "the docx was written");
            let pdf = dir.join("r.pdf");
            this.run_cmd("selectall", cx);
            this.write_pdf(&pdf);
            assert!(std::fs::read(&pdf).is_ok_and(|b| b.starts_with(b"%PDF")), "{}", this.status);
            let _ = std::fs::remove_dir_all(&dir);
        });

        fn sample_tables() -> usize {
            let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx")).unwrap();
            ooxml::read(std::io::Cursor::new(bytes)).unwrap().0.tables().count()
        }
    }

    /// An .xls is shown as the pages it prints, as an xlsx is, and the PDF is written from it
    #[gpui::test]
    fn an_xls_is_shown_as_its_pages(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("ow-xls-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("t.xls");
            std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sheet/tests/data/xls/sample_見積書.xls"), &src).unwrap();
            let before = std::fs::read(&src).unwrap();
            this.open(src.clone());
            let c = this.code.as_ref().expect("no page view");
            assert!(c.pages_only && this.view_only, "{}", this.status);
            let pv = c.pages.clone().expect("no pages");
            let words: String = pv.pages[0].0.pieces.iter().map(|p| p.text.as_str()).collect();
            assert!(!words.is_empty(), "the first page has no text");
            this.save_to(src.clone());
            assert_eq!(std::fs::read(&src).unwrap(), before, "the xls was written");
            let pdf = dir.join("t.pdf");
            this.write_pdf(&pdf);
            assert!(std::fs::read(&pdf).is_ok_and(|b| b.starts_with(b"%PDF")), "{}", this.status);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **An xlsx is shown as the pages it prints** (docs/design/
    /// template-merge.ja.adoc, "画面"): laid out as its PDF, shown only, and the
    /// PDF button writes the engine's PDF of the file. Saving never writes
    /// the workbook
    #[gpui::test]
    fn an_xlsx_is_shown_as_its_pages(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("ow-xlsx-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("t.xlsx");
            std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../templates/在庫台帳.xlsx"), &src).unwrap();
            let before = std::fs::read(&src).unwrap();
            this.open(src.clone());
            let c = this.code.as_ref().expect("no page view");
            assert!(c.pages_only && this.view_only, "{}", this.status);
            let pv = c.pages.clone().expect("no pages");
            assert!(!pv.pages.is_empty());
            let words: String = pv.pages[0].0.pieces.iter().map(|p| p.text.as_str()).collect();
            assert!(!words.is_empty(), "the first page has no text");
            this.save_to(src.clone());
            assert_eq!(std::fs::read(&src).unwrap(), before, "the workbook was written");
            let pdf = dir.join("t.pdf");
            this.write_pdf(&pdf);
            assert!(std::fs::read(&pdf).is_ok_and(|b| b.starts_with(b"%PDF")), "{}", this.status);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **An .adoc of data fills the Word or Excel template it names**
    /// (docs/design/template-merge.ja.adoc, "画面"): `:template: t.docx` makes the
    /// pages on the right the template with the data in it, the PDF is
    /// those pages, and Save As a docx writes the filled template. The data
    /// file itself is still saved as its text
    #[gpui::test]
    fn an_adoc_of_data_fills_the_template_it_names(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("ow-fill-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            // A Word template with a mark
            let form = typeset::adoc::parse("= 送付状\n\n{氏名} 様\n").unwrap();
            let t = dir.join("t.docx");
            ooxml::write(&form, std::fs::File::create(&t).unwrap()).unwrap();
            let data = "= データ\n:template: t.docx\n\n.基本\n|===\n|氏名 |山田 花子\n|===\n";
            let a = dir.join("d.adoc");
            std::fs::write(&a, data).unwrap();
            this.code_open = true;
            this.open(a.clone());
            let pv = crate::code::make_pages(this.job_now().expect("parses")).expect("pages");
            let words: String = pv.pages.iter().flat_map(|(l, _)| l.pieces.iter().map(|p| p.text.as_str())).collect();
            assert!(words.contains("山田 花子") && !words.contains("{氏名}"), "not filled: {words}");
            // Save As a docx: the filled template
            let out = dir.join("out.docx");
            this.save_to(out.clone());
            let (d, _) = ooxml::read(std::io::Cursor::new(std::fs::read(&out).expect("no docx"))).unwrap();
            assert!(d.body_text().contains("山田 花子 様"), "{}", d.body_text());
            assert_eq!(this.path.as_deref(), Some(a.as_path()));
            // The data file is still saved as its text
            this.save_to(a.clone());
            assert_eq!(std::fs::read_to_string(&a).unwrap(), data);
            // An Excel template, named by a cell's address
            std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../templates/在庫台帳.xlsx"), dir.join("t.xlsx")).unwrap();
            let b = dir.join("b.adoc");
            std::fs::write(&b, "= データ\n:template: t.xlsx\n\n.基本\n|===\n|A1 |検査の値\n|===\n").unwrap();
            this.open(b.clone());
            let pv = crate::code::make_pages(this.job_now().expect("parses")).expect("pages");
            let words: String = pv.pages.iter().flat_map(|(l, _)| l.pieces.iter().map(|p| p.text.as_str())).collect();
            assert!(words.contains("検査の値"), "the workbook was not filled: {words}");
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **Filling a field of a form and fixing a word, then saving the docx**
    /// (docs/design/display-as-picture.ja.adoc, step 6). The letters go in the way
    /// typing puts them (`ui::handler::replace`). After saving and opening
    /// again, the name is inside its content control, the fixed word is in
    /// the body, and the other fields are still there
    #[gpui::test]
    fn a_form_is_filled_and_a_word_fixed_in_a_docx(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/writer/03_申込書.docx");
            this.open(src);
            assert!(!this.native && this.code.is_none());
            let fields = this.sdt_names();
            // The name field: the second cell of the first row
            this.switch_target(Target::Cell { table: 0, row: 0, col: 1 });
            let end = this.ed.text().len();
            this.ed.move_to(end, false);
            ui::handler::replace(this, None, "山田 花子");
            // Fix a word in the body
            this.switch_target(Target::Body);
            let at = this.ed.text().find("薄い箱").expect("the word");
            this.ed.move_to(at, false);
            this.ed.move_to(at + "薄い箱".len(), true);
            ui::handler::replace(this, None, "薄い枠");
            let dir = std::env::temp_dir().join(format!("ow-form-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let out = dir.join("filled.docx");
            this.save_to(out.clone());
            let bytes = std::fs::read(&out).expect("saved");
            let _ = std::fs::remove_dir_all(&dir);
            let (doc, _) = ooxml::read(std::io::Cursor::new(bytes)).expect("reads again");
            assert!(doc.body_text().contains("薄い枠"), "the fixed word is lost");
            assert!(!doc.body_text().contains("薄い箱"));
            let table = doc.tables().next().expect("the table");
            let cell = &table.rows[0][1];
            let runs: Vec<&typeset::Run> = cell.paragraphs.iter().flat_map(|p| p.runs.iter()).collect();
            let named = runs
                .iter()
                .find(|r| r.text.contains("山田"))
                .expect("the name is not in the cell");
            // The field is named by its alias (`w:alias`, ECMA-376 17.5.2.1)
            assert_eq!(
                named.fmt.sdt.as_deref().map(|s| s.alias.as_str()),
                Some("氏名"),
                "the name is not inside its field"
            );
            this.set_doc(doc);
            assert_eq!(this.sdt_names(), fields, "fields went missing");
        });
    }

    /// **A press on the pages puts the caret on its text, and the caret
    /// brings the pages to its line** (src/code.rs)
    #[gpui::test]
    fn the_pages_and_the_text_point_at_each_other(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let dir = std::env::temp_dir().join(format!("ow-code-click-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("a.adoc");
            let text = "= 申請書\n\n== 目的\n\n目的は*太字*です。\n\n== 方法\n\n方法は三つあります。\n";
            std::fs::write(&src, text).unwrap();
            this.code_open = true;
            this.open(src);
            let pv = crate::code::make_pages(this.job_now().expect("parses")).expect("pages");
            this.code.as_mut().unwrap().pages = Some(std::sync::Arc::new(pv));
            let _ = this.code_pane(1.0, cx);
            let c = this.code.as_ref().unwrap();
            let pv = c.pages.clone().unwrap();
            let (li, l) = pv
                .lines
                .iter()
                .enumerate()
                .find(|(_, l)| l.chars.iter().any(|(ch, _)| *ch == '三'))
                .expect("the line on the page");
            let (_, cx_mm) = *l.chars.iter().find(|(ch, _)| *ch == '三').unwrap();
            let x = 12.0 + (cx_mm + 0.3) * c.pxmm;
            let y = c.tops[l.page] + (l.top_mm + l.h_mm / 2.0) * c.pxmm - c.scroll_px;
            this.code_click(x, y);
            assert_eq!(this.ed.cursor(), text.find('三').unwrap(), "the caret is not on the letter pressed");
            // The caret on the heading's markings brings the pages to the heading
            this.ed.move_to(text.find("== 目的").unwrap(), false);
            this.code_sync();
            let mark = this.code.as_ref().unwrap().mark.expect("a line is marked");
            let words: String = pv.lines[mark].chars.iter().map(|(ch, _)| *ch).collect();
            assert_eq!(words, "目的", "marked {words}");
            assert_ne!(mark, li);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }
}

/// Field updates follow Euro-Office: a field keeps its result until the user
/// updates it (F9, "Update field"); opening and saving do not work it out again.
#[cfg(test)]
mod field_update_tests {
    use crate::*;

    /// A heading that holds the bookmark `h1`, and a paragraph that holds a
    /// `PAGEREF` to it with the stale result "99"
    fn doc_with_stale_page_ref() -> typeset::Document {
        let mut d = typeset::adoc::parse("= 題\n\n[[h1]]\n== 第1章\n\n本文。\n").expect("parses");
        let mut p = typeset::Paragraph {
            runs: vec![typeset::Run {
                text: "99".into(),
                size_pt: None,
                font: None,
                fmt: typeset::CharFormat {
                    field: Some(typeset::RefField { name: "h1".into(), page: true }),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        p.style = typeset::ParaStyle::Body;
        d.blocks.push(typeset::Block::Para(p));
        d
    }

    fn ref_texts(w: &Writer) -> Vec<String> {
        w.doc
            .paragraphs()
            .flat_map(|p| p.runs.iter())
            .filter(|r| r.fmt.field.is_some())
            .map(|r| r.text.clone())
            .collect()
    }

    fn caret_in_the_reference(w: &mut Writer) {
        let text = w.ed.text().to_string();
        let at = text.rfind("99").expect("the result is in the text");
        w.ed.move_to(at + 1, false);
    }

    #[gpui::test]
    fn the_command_updates_the_field_at_the_caret_and_undo_brings_the_old_result_back(
        cx: &mut gpui::TestAppContext,
    ) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(doc_with_stale_page_ref());
            // Not in a field: nothing to update
            this.ed.move_to(0, false);
            assert!(!this.updatable_field_here());
            this.run_cmd("update-field", cx);
            assert_eq!(ref_texts(this), vec!["99"], "a caret outside a field updated it");
            // In the field: it is updated to the page of the bookmark
            caret_in_the_reference(this);
            assert!(this.updatable_field_here(), "the menu would not offer the update");
            this.run_cmd("update-field", cx);
            let page = ref_texts(this).remove(0);
            assert_ne!(page, "99", "the result was not updated");
            assert!(page.chars().all(|c| c.is_ascii_digit()), "not a page number: {page}");
            assert!(this.dirty);
            // Undo brings the old result back, in one step
            this.undo_step();
            assert_eq!(ref_texts(this), vec!["99"]);
            this.redo_step();
            assert_eq!(ref_texts(this), vec![page]);
        });
    }

    #[gpui::test]
    fn a_selection_updates_the_fields_in_it(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(doc_with_stale_page_ref());
            let len = this.ed.text().len();
            this.ed.move_to(0, false);
            this.ed.move_to(len, true);
            this.run_cmd("update-field", cx);
            assert_ne!(ref_texts(this), vec!["99"], "the selection did not update the field");
        });
    }

    #[gpui::test]
    fn saving_keeps_the_stored_result(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.set_doc(doc_with_stale_page_ref());
            this.native = false; // a docx
            let out = this.doc_for_save(None);
            let kept: Vec<String> = out
                .paragraphs()
                .flat_map(|p| p.runs.iter())
                .filter(|r| r.fmt.field.is_some())
                .map(|r| r.text.clone())
                .collect();
            assert_eq!(kept, vec!["99"], "saving worked the field out again");
        });
    }

    /// An .adoc has no stored result (the text of `<<name>>` is the name), so
    /// the docx made from it gets the worked-out value
    #[gpui::test]
    fn an_adoc_works_the_reference_out_for_the_docx_it_makes(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.set_doc(doc_with_stale_page_ref());
            this.native = true;
            let out = this.doc_for_save(None);
            let got: Vec<String> = out
                .paragraphs()
                .flat_map(|p| p.runs.iter())
                .filter(|r| r.fmt.field.is_some())
                .map(|r| r.text.clone())
                .collect();
            assert_ne!(got, vec!["99"]);
        });
    }

    /// The page numbers inside a table of contents are fields too: the caret in
    /// a line updates all of them, and "Update table of contents" gives fresh
    /// numbers
    #[gpui::test]
    fn the_page_numbers_in_a_table_of_contents_are_updated(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let mut d = doc_with_stale_page_ref();
            if let Some(typeset::Block::Para(p)) = d.blocks.last_mut() {
                p.style = typeset::ParaStyle::Toc(1);
                p.runs.insert(
                    0,
                    typeset::Run { text: "第1章 ".into(), size_pt: None, font: None, fmt: Default::default() },
                );
            }
            this.set_doc(d);
            // The caret on the title part of the line is in the table of contents
            let text = this.ed.text().to_string();
            this.ed.move_to(text.rfind("第1章").unwrap() + 1, false);
            assert!(this.updatable_field_here());
            this.run_cmd("update-field", cx);
            assert_ne!(ref_texts(this), vec!["99"], "the page number of the line was not updated");
            this.undo_step();
            assert_eq!(ref_texts(this), vec!["99"]);
            // "Update table of contents" makes the lines new, with the page number
            this.run_cmd("toc-update", cx);
            let toc: Vec<String> = this
                .doc
                .paragraphs()
                .filter(|p| matches!(p.style, typeset::ParaStyle::Toc(_)))
                .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
                .collect();
            assert!(!toc.is_empty());
            assert!(toc.iter().all(|l| !l.contains("99")), "a stale number stayed in the table of contents: {toc:?}");
        });
    }
}

/// **Review: accepting and rejecting tracked changes, the display modes**
/// (Euro-Office's review tab; see `review.rs`)
#[cfg(test)]
mod review_tests {
    use crate::*;

    const BODY: &str = r#"<w:p><w:r><w:t>Before </w:t></w:r><w:ins w:id="1" w:author="Aki" w:date="2026-10-30T09:00:00Z"><w:r><w:t>new</w:t></w:r></w:ins><w:del w:id="2" w:author="Bo" w:date="2026-10-31T01:02:03Z"><w:r><w:delText>old</w:delText></w:r></w:del><w:r><w:t> after.</w:t></w:r></w:p><w:p><w:ins w:id="3" w:author="Aki" w:date="2026-10-30T09:00:00Z"><w:r><w:t>Second</w:t></w:r></w:ins></w:p>"#;

    fn doc() -> Document {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{BODY}</w:body></w:document>"#
        );
        ooxml::parse_document_xml(&xml).0
    }

    fn writer(cx: &mut gpui::TestAppContext) -> gpui::Entity<Writer> {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.view_only = false;
            this.set_doc(doc());
        });
        w
    }

    /// The saved XML without the numbers of the changes, which are taken again each time
    fn strip_ids(xml: &str) -> String {
        let mut out = String::new();
        let mut rest = xml;
        while let Some(i) = rest.find(" w:id=\"") {
            out.push_str(&rest[..i]);
            let tail = &rest[i + 7..];
            rest = &tail[tail.find('"').map_or(0, |j| j + 1)..];
        }
        out.push_str(rest);
        out
    }

    fn kinds(this: &Writer) -> Vec<typeset::ChangeKind> {
        this.doc.tracked_changes().iter().map(|c| c.kind).collect()
    }

    /// The buttons are on the review tab in Euro-Office's order and the ones
    /// that open a list open the list the commands expect
    #[gpui::test]
    fn the_review_buttons_follow_the_order_of_euro_office(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, cx| {
            let tab = ui::ribbon::skeleton().iter().find(|t| t.name == "Collaboration").unwrap().cmds;
            let ids: Vec<&str> = tab.iter().map(|c| c.id).collect();
            let at = |id: &str| ids.iter().position(|x| *x == id).unwrap();
            assert!(at("track-changes") < at("review-view"));
            assert!(at("review-view") < at("review-prev") && at("review-prev") < at("review-next"));
            assert!(at("review-next") < at("review-accept") && at("review-accept") < at("review-reject"));
            assert!(at("review-reject") < at("co-history"));
            for id in ["review-view", "review-accept", "review-reject"] {
                this.run_cmd(id, cx);
                assert_eq!(this.open_list, Some(match id { "review-view" => "review-view", "review-accept" => "review-accept", _ => "review-reject" }));
                assert!(!this.list_items(id).is_empty());
                this.open_list = None;
            }
            let modes: Vec<String> = this.list_items("review-view").into_iter().map(|(k, _)| k).collect();
            assert_eq!(modes, ["markup", "simple", "final", "original"]);
        });
    }

    /// Accept all: the text is as it was shown, no change is left, and one
    /// undo brings every change back
    #[gpui::test]
    fn accept_all_is_one_undo_step(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, cx| {
            assert_eq!(kinds(this).len(), 3);
            this.run_cmd("review-accept", cx);
            this.choose_list("review-accept", "all", cx);
            assert!(this.doc.tracked_changes().is_empty());
            assert!(this.dirty);
            assert_eq!(this.doc.body_text(), "Before new after.\nSecond");
            this.undo_step();
            assert_eq!(kinds(this).len(), 3, "one undo did not bring all of them back");
            this.redo_step();
            assert!(this.doc.tracked_changes().is_empty());
        });
    }

    #[gpui::test]
    fn reject_all_puts_the_old_text_back(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, cx| {
            this.run_cmd("review-reject", cx);
            this.choose_list("review-reject", "all", cx);
            assert!(this.doc.tracked_changes().is_empty());
            // "new" goes, "old" comes back, and the paragraph that was only an insertion goes empty
            assert_eq!(this.doc.body_text(), "Before old after.\n");
            // The editor shows the new text
            assert_eq!(this.ed.text(), "Before old after.\n");
            this.undo_step();
            assert_eq!(this.doc.body_text(), "Before new after.\nSecond");
        });
    }

    /// Next and Previous select the changes in order and stay at the ends
    #[gpui::test]
    fn next_and_previous_walk_the_changes(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, cx| {
            let n = this.doc.tracked_changes().len();
            this.ed.move_to(0, false);
            this.run_cmd("review-next", cx);
            assert_eq!(this.review_cur.as_ref().map(|c| c.0), Some(0));
            this.run_cmd("review-next", cx);
            assert_eq!(this.review_cur.as_ref().map(|c| c.0), Some(1));
            for _ in 0..5 {
                this.run_cmd("review-next", cx);
            }
            assert_eq!(this.review_cur.as_ref().map(|c| c.0), Some(n - 1), "went past the last change");
            // The selection is the change
            let c = this.doc.tracked_changes().pop().unwrap();
            let sel = this.ed.selection();
            assert_eq!((sel.start, sel.end), (c.place.start, c.place.end.min(this.ed.text().len())));
            for _ in 0..5 {
                this.run_cmd("review-prev", cx);
            }
            assert_eq!(this.review_cur.as_ref().map(|c| c.0), Some(0), "went before the first change");
        });
    }

    /// "Accept" on the current change takes the one Next picked, and goes on to the next one
    #[gpui::test]
    fn accept_current_takes_the_picked_change_and_goes_on(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, cx| {
            this.ed.move_to(0, false);
            this.run_cmd("review-next", cx);
            let first = this.doc.tracked_changes()[0].clone();
            this.run_cmd("review-accept", cx);
            this.choose_list("review-accept", "current", cx);
            let left = this.doc.tracked_changes();
            assert_eq!(left.len(), 2, "{:?}", left.iter().map(|c| c.kind).collect::<Vec<_>>());
            assert!(!left.iter().any(|c| c.kind == first.kind && c.text == first.text && c.place == first.place));
            // It went on to the next change, and that is the current one now
            assert!(this.review_cur.is_some());
            this.undo_step();
            assert_eq!(this.doc.tracked_changes().len(), 3);
        });
    }

    /// A caret in a change is enough for "current"; a caret away from every change does nothing
    #[gpui::test]
    fn accept_current_at_the_caret(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, cx| {
            // In "Before |new|"
            this.ed.move_to(9, false);
            this.review_cur = None;
            this.review_resolve(typeset::RevAction::Reject, false);
            assert_eq!(this.doc.body_text().lines().next().unwrap(), "Before  after.");
            // Away from the changes
            let (_, _) = (cx, 0);
            let n = this.doc.tracked_changes().len();
            this.ed.move_to(2, false);
            this.review_cur = None;
            let before = this.doc.body_text();
            this.review_resolve(typeset::RevAction::Accept, false);
            assert_eq!(this.doc.body_text(), before);
            assert_eq!(this.doc.tracked_changes().len(), n);
        });
    }

    /// The edits recorded by "Track changes" are changes that can be accepted and rejected
    #[gpui::test]
    fn recorded_edits_can_be_rejected(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.native = false;
            this.view_only = false;
            this.set_doc(Document::plain("one\ntwo"));
            this.track = true;
            this.track_base = Some(crate::track::TrackBase::of(&this.doc));
            this.ed.move_to(3, false);
            this.before_edit(true);
            this.ed.insert("!");
            this.on_edited();
            assert!(!this.doc.tracked_changes().is_empty(), "the recording stands in the model at once");
            this.review_resolve(typeset::RevAction::Reject, true);
            assert_eq!(this.doc.body_text(), "one\ntwo");
            assert!(this.doc.tracked_changes().is_empty());
            // And the recording goes on from here
            assert_eq!(this.track_base.as_ref().map(|b| b.body_texts()), Some(vec!["one".to_string(), "two".to_string()]));
        });
    }

    /// Final and Original show the document as if the changes were accepted or
    /// rejected, nothing can be typed, the saved file is the real document, and
    /// leaving the mode brings the real document back
    #[gpui::test]
    fn the_display_modes_show_copies_and_the_file_stays_the_same(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, cx| {
            let saved_before = strip_ids(&ooxml::write_document_xml(&this.doc_for_save(None)));
            this.run_cmd("review-view", cx);
            this.choose_list("review-view", "original", cx);
            assert!(this.review_locked());
            assert_eq!(this.doc.body_text(), "Before old after.\n");
            assert_eq!(this.ed.text(), "Before old after.\n");
            assert!(this.protected());
            assert!(this.doc.tracked_changes().is_empty(), "the copy shows no marks");
            // Typing is refused
            assert!(this.typing_blocked(false));
            // A command that edits says why it does not
            this.run_cmd("bold", cx);
            assert_eq!(this.status.as_ref(), ui::t!("review_view_locked"));
            // Accepting is refused too
            this.review_resolve(typeset::RevAction::Accept, true);
            assert_eq!(this.status.as_ref(), ui::t!("review_view_locked"));
            // The page pictures and the PDF are made from the copy
            assert!(this.page_src.as_ref().is_some_and(|p| p.doc.body_text() == "Before old after.\n"));
            // The file is the real document
            let saved = strip_ids(&ooxml::write_document_xml(&this.doc_for_save(None)));
            assert_eq!(saved, saved_before);
            // Final
            this.choose_list("review-view", "final", cx);
            assert_eq!(this.doc.body_text(), "Before new after.\nSecond");
            assert!(this.page_src.as_ref().is_some_and(|p| p.doc.body_text() == "Before new after.\nSecond"));
            assert_eq!(strip_ids(&ooxml::write_document_xml(&this.doc_for_save(None))), saved_before);
            // Back to editing
            this.choose_list("review-view", "simple", cx);
            assert!(!this.review_locked());
            assert_eq!(this.doc.tracked_changes().len(), 3);
            assert_eq!(this.ed.text(), "Before new after.\nSecond");
            assert!(!this.protected());
            this.choose_list("review-view", "markup", cx);
            assert_eq!(strip_ids(&ooxml::write_document_xml(&this.doc_for_save(None))), saved_before);
        });
    }

    /// A docx that is shown only can still be looked at in every mode, but its changes are not judged
    #[gpui::test]
    fn a_view_only_docx_has_the_modes_but_no_accept(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, cx| {
            this.view_only = true;
            this.run_cmd("review-accept", cx);
            assert_eq!(this.open_list, None, "the list opened on a docx that is shown only");
            this.review_resolve(typeset::RevAction::Accept, true);
            assert_eq!(this.doc.tracked_changes().len(), 3);
            this.run_cmd("review-view", cx);
            assert_eq!(this.open_list, Some("review-view"));
            this.choose_list("review-view", "final", cx);
            assert!(this.review_locked());
        });
    }

    /// With "only tracked changes" protection the changes are not judged by whoever types
    #[gpui::test]
    fn tracked_changes_protection_keeps_accept_and_reject_off(cx: &mut gpui::TestAppContext) {
        let w = writer(cx);
        w.update(cx, |this, _cx| {
            this.doc.protection = Some("trackedChanges".into());
            this.review_resolve(typeset::RevAction::Accept, true);
            assert_eq!(this.status.as_ref(), ui::t!("review_protected"));
            assert_eq!(this.doc.tracked_changes().len(), 3);
        });
    }

    /// A change in a table cell is found, selected in the cell, and judged there
    #[gpui::test]
    fn changes_in_table_cells_are_reached(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let xml = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>text</w:t></w:r></w:p><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r><w:ins w:id="1" w:author="Aki" w:date="2026-10-30T09:00:00Z"><w:r><w:t>bc</w:t></w:r></w:ins></w:p></w:tc></w:tr></w:tbl><w:p/></w:body></w:document>"#;
            this.native = false;
            this.view_only = false;
            this.set_doc(ooxml::parse_document_xml(xml).0);
            this.ed.move_to(0, false);
            this.run_cmd("review-next", cx);
            assert_eq!(this.target, Target::Cell { table: 0, row: 0, col: 0 });
            let sel = this.ed.selection();
            assert_eq!(&this.ed.text()[sel], "bc");
            this.review_resolve(typeset::RevAction::Reject, false);
            assert_eq!(this.doc.tables().next().unwrap().rows[0][0].paragraphs[0].runs.iter().map(|r| r.text.as_str()).collect::<String>(), "a");
            assert!(this.doc.tracked_changes().is_empty());
        });
    }

    /// An odt with changes (made by LibreOffice, see tools/odt_revision_samples.py) is
    /// judged and shown in the four modes like a docx, recording is on when the file says
    /// so, and the file saved from it keeps the changes
    #[gpui::test]
    fn an_odt_with_changes_is_reviewed_like_a_docx(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let dir = std::env::temp_dir().join(format!("writer-odt-review-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            this.open_odt(&dir.join("changes-basic.odt"), include_bytes!("../../odt/testdata/changes-basic.odt").to_vec());
            this.release_lock();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(this.track, "the file says recording is on");
            assert_eq!(this.doc.tracked_changes().len(), 4);
            let shown = this.doc.body_text();
            assert_eq!(shown, "The brown and red fox ver the lazy dog.\nA second paragraph stays as it is.");
            // The four modes
            this.run_cmd("review-view", cx);
            this.choose_list("review-view", "original", cx);
            assert_eq!(this.doc.body_text(), "The quick brown fox jumps over the lazy dog.\nA second paragraph stays as it is.");
            this.choose_list("review-view", "final", cx);
            assert_eq!(this.doc.body_text(), shown);
            this.choose_list("review-view", "markup", cx);
            assert_eq!(this.doc.tracked_changes().len(), 4);
            // The file saved from it keeps the changes
            let xml = ooxml::write_document_xml(&this.doc_for_save(None));
            assert_eq!(xml.matches("<w:ins ").count(), 2, "the insertion and the one a deletion is inside of");
            assert_eq!(xml.matches("<w:del ").count(), 3);
            // Reject all: the original text; one undo brings the changes back; then accept all
            this.review_resolve(typeset::RevAction::Reject, true);
            assert!(this.doc.tracked_changes().is_empty());
            assert_eq!(this.doc.body_text(), "The quick brown fox jumps over the lazy dog.\nA second paragraph stays as it is.");
            this.undo_step();
            assert_eq!(this.doc.tracked_changes().len(), 4);
            this.review_resolve(typeset::RevAction::Accept, true);
            assert_eq!(this.doc.body_text(), shown);
        });
    }

    /// The borders button on a paragraph of an odt draws the four sides, the odt written from it
    /// has them, and a second press takes them off (the way Euro-Office's button does it)
    #[gpui::test]
    fn the_borders_button_works_on_an_odt_paragraph(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            let dir = std::env::temp_dir().join(format!("writer-odt-borders-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            this.open_odt(&dir.join("contextual-off-neighbour.odt"), include_bytes!("../../odt/testdata/contextual-off-neighbour.odt").to_vec());
            this.release_lock();
            let _ = std::fs::remove_dir_all(&dir);
            this.view_only = false;
            this.native = false;
            this.ed.move_to(0, false);
            this.ed.move_to(1, true);
            this.run_cmd("borders", cx);
            let p = this.doc.paragraphs().next().unwrap();
            assert!(p.border.top && p.border.bottom && p.border.left && p.border.right && p.border_explicit);
            let (bytes, _) = odt::write_bytes(&this.doc_for_save(None)).expect("odt");
            let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
            let mut c = String::new();
            std::io::Read::read_to_string(&mut z.by_name("content.xml").expect("content"), &mut c).expect("text");
            assert!(c.contains("fo:border-top=\"0.5pt solid"), "{c}");
            this.run_cmd("borders", cx);
            let p = this.doc.paragraphs().next().unwrap();
            assert!(!p.border.top && !p.boxed);
        });
    }

    /// A heading made of a paragraph of an odt is of the file's heading style, not of the style the
    /// paragraph had, and back in the text it is of the standard style
    #[gpui::test]
    fn a_heading_made_in_an_odt_takes_the_style_of_the_file(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let dir = std::env::temp_dir().join(format!("writer-odt-heading-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            this.open_odt(&dir.join("contextual-off-neighbour.odt"), include_bytes!("../../odt/testdata/contextual-off-neighbour.odt").to_vec());
            this.release_lock();
            let _ = std::fs::remove_dir_all(&dir);
            this.view_only = false;
            this.native = false;
            this.ed.move_to(0, false);
            this.set_para_style(2);
            let p = this.doc.paragraphs().next().unwrap();
            assert_eq!((p.style, p.style_id.as_deref()), (typeset::ParaStyle::Heading(2), None));
            let (bytes, _) = odt::write_bytes(&this.doc_for_save(None)).expect("odt");
            let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
            let mut c = String::new();
            std::io::Read::read_to_string(&mut z.by_name("content.xml").expect("content"), &mut c).expect("text");
            assert!(c.contains("text:outline-level=\"2\"") && c.contains("Heading_20_2"), "{c}");
            this.set_para_style(0);
            let p = this.doc.paragraphs().next().unwrap();
            assert_eq!((p.style, p.style_id.as_deref()), (typeset::ParaStyle::Body, Some("Standard")));
        });
    }

    /// An odt that says recording is on opens with the Track changes switch on, also when it
    /// holds no change
    #[gpui::test]
    fn an_odt_with_recording_on_turns_the_switch_on(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            assert!(!this.track);
            let dir = std::env::temp_dir().join(format!("writer-odt-rec-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            this.open_odt(&dir.join("changes-recording.odt"), include_bytes!("../../odt/testdata/changes-recording.odt").to_vec());
            this.release_lock();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(this.track);
            assert!(this.track_base.is_some());
            assert!(this.doc.tracked_changes().is_empty());
        });
    }
    /// A template (.dotx, .ott) opens as a new untitled document with its content: it keeps no
    /// path, so saving asks for a name, and a save under another name leaves the template as it was
    #[gpui::test]
    fn a_template_opens_as_a_new_untitled_document(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-tmpl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        for name in ["見積書.dotx", "見積書.ott"] {
            let p = dir.join(name);
            w.update(cx, |this, _| {
                this.set_doc(typeset::Document::plain("見積書"));
                this.save_to(p.clone());
                assert!(p.exists(), "{}", this.status);
            });
            let before = std::fs::read(&p).unwrap();
            let d = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
            d.update(cx, |this, _| {
                this.open(p.clone());
                assert!(this.doc.paragraphs().map(para_text).any(|t| t.contains("見積書")), "{name}: the content is the template's");
                assert!(this.path.is_none(), "{name}: a template opens untitled");
                assert!(!this.dirty && this.my_lock.is_none());
                assert_eq!(this.shown_path(), Some(p.as_path()), "{name}: the title shows the template's name");
                // Saved as a document, the template stays as it was
                let copy = dir.join(format!("控え-{name}.docx"));
                this.save_to(copy.clone());
                assert_eq!(this.path.as_deref(), Some(copy.as_path()), "{}", this.status);
                assert_eq!(this.shown_path(), Some(copy.as_path()), "{name}: after saving the new name shows");
                let mut z = zip::ZipArchive::new(std::io::Cursor::new(std::fs::read(&copy).unwrap())).unwrap();
                let mut ct = String::new();
                std::io::Read::read_to_string(&mut z.by_name("[Content_Types].xml").unwrap(), &mut ct).unwrap();
                assert!(ct.contains("wordprocessingml.document.main+xml") && !ct.contains("template.main"), "{ct}");
            });
            assert_eq!(std::fs::read(&p).unwrap(), before, "{name}: the template was written over");
            // And the file type of each template written is the template type
            let mut z = zip::ZipArchive::new(std::io::Cursor::new(before)).unwrap();
            if name.ends_with("ott") {
                let mut m = String::new();
                std::io::Read::read_to_string(&mut z.by_name("mimetype").unwrap(), &mut m).unwrap();
                assert_eq!(m, "application/vnd.oasis.opendocument.text-template");
            } else {
                let mut ct = String::new();
                std::io::Read::read_to_string(&mut z.by_name("[Content_Types].xml").unwrap(), &mut ct).unwrap();
                assert!(ct.contains("wordprocessingml.template.main+xml"), "{ct}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A .doc opens in the writer through the path the app uses, shows the text of its docx
    /// twin, and keeps no path: Save proposes the same name with .docx and never writes the .doc
    #[gpui::test]
    fn a_doc_opens_untitled_and_saving_proposes_a_docx(cx: &mut gpui::TestAppContext) {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ooxml/testdata/word97");
        let dir = std::env::temp_dir().join(format!("writer-doc97-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for stem in ["minutes", "monthly", "06-japanese-properties"] {
            let p = dir.join(format!("{stem}.doc"));
            std::fs::copy(data.join(format!("{stem}.doc")), &p).unwrap();
            let before = std::fs::read(&p).unwrap();
            let (twin, _) = ooxml::read(std::fs::File::open(data.join(format!("{stem}.docx"))).unwrap()).unwrap();
            let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
            w.update(cx, |this, _| {
                this.open(p.clone());
                assert!(this.path.is_none(), "{stem}: a doc opens untitled: {}", this.status);
                assert!(!this.dirty && this.my_lock.is_none());
                let a: String = this.doc.paragraphs().map(para_text).collect::<Vec<_>>().join("\n");
                let b: String = twin.paragraphs().map(para_text).collect::<Vec<_>>().join("\n");
                assert!(!a.trim().is_empty(), "{stem}: nothing was read");
                assert_eq!(a.chars().filter(|c| !c.is_whitespace()).collect::<String>(), b.chars().filter(|c| !c.is_whitespace()).collect::<String>(), "{stem}");
                assert_eq!(this.save_proposal(), Some((dir.clone(), format!("{stem}.docx"))));
                assert_eq!(this.shown_path(), Some(p.as_path()), "{stem}: the title shows the doc name");
                let (d, n) = this.save_proposal().unwrap();
                this.save_to(d.join(n));
                assert_eq!(this.path.as_deref(), Some(dir.join(format!("{stem}.docx")).as_path()), "{}", this.status);
                assert_eq!(this.save_proposal(), Some((dir.clone(), format!("{stem}.docx"))));
                assert_eq!(this.export_proposal("pdf", "x"), (Some(dir.clone()), format!("{stem}.pdf")));
                assert_eq!(this.shown_path(), Some(dir.join(format!("{stem}.docx")).as_path()));
            });
            assert_eq!(std::fs::read(&p).unwrap(), before, "{stem}: the doc was written over");
        }
        // New proposes nothing
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(dir.join("minutes.doc"));
            assert!(this.save_proposal().is_some());
            assert!(this.new_doc());
            assert!(this.save_proposal().is_none());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An odt is saved as an odt, to the same file (Ctrl+S): what is typed in comes back
    /// when the file is read again, the recording of changes goes on, and what the odt cannot
    /// hold is on the notes and in the status line
    #[gpui::test]
    fn an_odt_is_saved_as_an_odt(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-odt-save-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("見本.odt");
        std::fs::write(&path, include_bytes!("../../odt/testdata/changes-recording.odt")).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.open(path.clone());
            assert_eq!(this.path.as_ref(), Some(&path), "the odt is the file being edited");
            assert!(!this.dirty && this.odt_source);
            assert!(this.track);
            this.ed.move_to(0, false);
            this.ed.insert("追加");
            this.dirty = true;
            this.save(false, cx);
            assert!(!this.dirty, "{}", this.status);
            // The file is an odt and the recorded edit is a change of it
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.starts_with(b"PK"));
            let (d, rep) = odt::read(std::io::Cursor::new(&bytes)).unwrap();
            assert!(rep.record_changes, "recording is still on");
            assert!(d.body_text().starts_with("追加"), "{}", d.body_text());
            assert_eq!(d.tracked_changes().len(), 1);
            // The path stays the odt
            assert_eq!(this.path.as_ref(), Some(&path));
            this.release_lock();
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A picture of a format that cannot be told is written as a part Word cannot open. The
    /// save says so in the status line and puts it on the notes (`get_warnings`), not on the
    /// warnings of the program (`part_take_save_warnings`: they are for a loss of the format).
    #[gpui::test]
    fn a_docx_save_says_what_it_could_not_write(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-docx-lost-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("lost.docx");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let mut d = Document::plain("one");
            if let typeset::Block::Para(p) = &mut d.blocks[0] {
                p.images_new.push(typeset::InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1, 2, 3]), w_mm: 10.0, h_mm: 10.0,
                    tex: None, src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() });
            }
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            this.save_to(path.clone());
            assert!(std::fs::metadata(&path).is_ok(), "{}", this.status);
            assert!(this.status.contains("下に並べました") || this.status.contains("listed below"), "{}", this.status);
            assert!(this.part_warnings().iter().any(|n| n.contains("画像") && n.contains("保存で失われる")), "{:?}", this.notes);
            assert!(this.part_take_save_warnings().is_empty());
            this.release_lock();
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The macros dialog of View > Macros (stage 2 of docs/design/python-macro.ja.adoc)
mod macros_dialog_tests {
    use crate::*;
    use gpui::AppContext;

    // The one lock of the tests that name the binder (the work folder is process-wide)
    use crate::macro_tests::SERIAL as BINDER;

    /// The dialog opens on a document shown only, takes the keys itself, and
    /// saves into the document's folder; Cancel leaves the folder alone.
    #[gpui::test]
    fn the_dialog_opens_takes_the_keys_and_saves_to_the_binder(cx: &mut gpui::TestAppContext) {
        let _g = BINDER.lock().unwrap_or_else(|e| e.into_inner());
        let b = std::env::temp_dir().join(format!("ow-wdlg-binder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&b);
        std::fs::create_dir_all(&b).unwrap();
        pyrun::set_work_dir(Some(b.clone()));
        pyrun::trust::trust_in_memory(&b);
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("本文です。"));
            // A docx that is only shown: the button is not refused
            this.view_only = true;
            this.run_cmd("macros", cx);
            assert!(this.macro_dlg.is_some(), "the dialog did not open on a view-only document: {}", this.status);
            assert!(this.macro_dlg.as_ref().unwrap().binder.is_some());
            this.macro_act(ui::macrodlg::Act::Add(ui::macrodlg::Kind::Macro), cx);
            let before = this.ed.text().to_string();
            ui::handler::replace(this, None, "# typed\n");
            assert_eq!(this.ed.text(), before, "the typed letters reached the document");
            assert!(!this.dirty, "typing in the dialog made the document dirty");
            let code = this.macro_dlg.as_ref().unwrap().selected().unwrap().edit.ed.text().to_string();
            assert!(code.starts_with("# typed"), "{code}");
            // Cancel writes nothing
            this.macro_act(ui::macrodlg::Act::Cancel, cx);
            assert!(this.macro_dlg.is_none());
            assert!(!b.join("pyproject.toml").exists());
            // Save writes the file and the line of pyproject.toml
            this.run_cmd("macros", cx);
            this.macro_act(ui::macrodlg::Act::Add(ui::macrodlg::Kind::Macro), cx);
            this.macro_act(ui::macrodlg::Act::Save, cx);
            assert!(this.macro_dlg.is_none());
            let found = pyrun::entry::discover_here();
            assert!(found.get(pyrun::entry::PLUGINS, &format!("{} 1", ui::t!("macro_macro"))).is_some(), "{:?}", found.entries);
            // Writer shows no list of custom functions
            this.run_cmd("macros", cx);
            assert!(!this.macro_dlg.as_ref().unwrap().calc);
        });
        pyrun::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&b);
    }

    /// A macro run takes the document's undo checkpoint while the dialog is open
    /// (its result is one Ctrl+Z away), and Ctrl+Z in the dialog undoes the code only.
    #[gpui::test]
    fn a_macro_run_is_one_undo_step_and_undo_in_the_dialog_is_the_codes(cx: &mut gpui::TestAppContext) {
        let _g = BINDER.lock().unwrap_or_else(|e| e.into_inner());
        pyrun::set_work_dir(None);
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("本文です。"));
            this.run_cmd("macros", cx);
            let before = this.undo_stack.len();
            this.acted = false;
            this.checkpoint(false);
            assert_eq!(this.undo_stack.len(), before + 1, "no checkpoint is taken while the dialog is open");
            this.macro_act(ui::macrodlg::Act::Cancel, cx);
            // With the dialog open, undo goes to the code and leaves the document
            this.run_cmd("macros", cx);
            this.macro_dlg.as_mut().unwrap().rename = Some(typeset::Editor::new(""));
            let n = this.undo_stack.len();
            this.undo_step();
            assert_eq!(this.undo_stack.len(), n, "the dialog's undo took the document's step");
        });
    }

    /// The Plugins tab has no buttons of its own: it shows only while the binder
    /// holds at least one `officework.ribbon` entry (a button of the user's own).
    #[gpui::test]
    fn the_plugins_tab_shows_only_with_a_user_button(cx: &mut gpui::TestAppContext) {
        let _g = BINDER.lock().unwrap_or_else(|e| e.into_inner());
        let b = std::env::temp_dir().join(format!("ow-wplug-binder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&b);
        std::fs::create_dir_all(&b).unwrap();
        pyrun::set_work_dir(Some(b.clone()));
        pyrun::trust::trust_in_memory(&b);
        ui::ribbon::refresh_user_cmds();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let plugins = ui::ribbon::skeleton().iter().position(|t| t.name == "Plugins").expect("Plugins tab");
        w.update(cx, |this, _| {
            assert!(this.tab_hidden_now(plugins), "the Plugins tab shows with no button");
        });
        pyrun::entry::add_entry(&b, pyrun::entry::RIBBON, "Make invoice", None).unwrap();
        ui::ribbon::refresh_user_cmds();
        w.update(cx, |this, _| {
            assert!(!this.tab_hidden_now(plugins), "the Plugins tab is hidden although there is a button");
        });
        pyrun::set_work_dir(None);
        ui::ribbon::refresh_user_cmds();
        let _ = std::fs::remove_dir_all(&b);
    }

    /// Without a saved document there is no folder: the add button says so.
    #[gpui::test]
    fn without_a_folder_the_add_button_asks_to_save_first(cx: &mut gpui::TestAppContext) {
        let _g = BINDER.lock().unwrap_or_else(|e| e.into_inner());
        pyrun::set_work_dir(None);
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.run_cmd("macros", cx);
            this.macro_act(ui::macrodlg::Act::Add(ui::macrodlg::Kind::Macro), cx);
            assert_eq!(this.status.as_ref(), ui::t!("macros_save_document_first"));
            assert!(this.macro_dlg.as_ref().unwrap().items.is_empty());
        });
    }

    /// The pictures of an `.adoc` that name `https://` addresses: with the setting "web" the
    /// document opens at once with the pictures waiting, a job is noted, and the answers of the
    /// fetch are filled in afterwards. The fetch itself is not run here (no network): the
    /// answers are given by hand
    #[gpui::test]
    fn web_pictures_wait_at_open_and_are_filled_when_the_answers_come(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-webpics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let adoc = dir.join("web.adoc");
        std::fs::write(&adoc, "= T\n\nimage::https://example.com/a.png[A]\n\nimage::https://example.com/b.png[B]\n").unwrap();
        let other = dir.join("other.adoc");
        std::fs::write(&other, "= Other\n\nbody\n").unwrap();
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend_from_slice(&[0, 0, 0, 96, 0, 0, 0, 48, 8, 6, 0, 0, 0]);

        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            // The default does not wait for anything
            this.open(adoc.clone());
            assert!(this.web_job.is_none());
            assert_eq!(this.notes.iter().filter(|n| n.contains("Web の絵は読み込みません")).count(), 2, "{:?}", this.notes);

            this.image_from = typeset::adoc::ImageFrom::Web;
            this.open(adoc.clone());
            let (ticket, urls) = this.web_job.clone().expect("a job is noted");
            assert_eq!(ticket, this.opened);
            assert_eq!(urls, vec!["https://example.com/a.png".to_string(), "https://example.com/b.png".to_string()]);
            assert!(this.notes.is_empty(), "nothing is said while the pictures wait: {:?}", this.notes);
            assert!(!this.dirty);

            // A picture that is changed while the fetch runs is not filled
            let mut got = std::collections::HashMap::new();
            got.insert("https://example.com/a.png".to_string(), Ok(png.clone()));
            got.insert("https://example.com/b.png".to_string(), Err("時間切れです".to_string()));
            // An answer for a file that is not the one shown is dropped
            this.web_fill(ticket - 1, &got);
            assert!(this.doc.paragraphs().all(|p| p.images_new.iter().all(|i| i.bytes.is_empty())));
            this.web_fill(ticket, &got);
            let ps: Vec<_> = this.doc.paragraphs().filter(|p| !p.images_new.is_empty()).collect();
            assert_eq!(ps[0].images_new[0].bytes.len(), png.len());
            assert_eq!(ps[1].runs[0].text, "[図: B]");
            assert!(this.notes.iter().any(|n| n.contains("b.png") && n.contains("時間切れです")), "{:?}", this.notes);
            assert!(!this.dirty, "filling a picture is not an edit");

            // Another file is opened: the answers of the first are dropped
            this.open(adoc.clone());
            let (t2, _) = this.web_job.clone().unwrap();
            this.open(other.clone());
            this.web_fill(t2, &got);
            assert!(this.doc.paragraphs().all(|p| p.images_new.is_empty()));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The fetch runs on another thread and comes back to the window. A web address that is this
    /// machine is refused before any connection, so the test needs no network
    #[gpui::test]
    fn the_background_fetch_comes_back_with_a_note_for_a_refused_address(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-webbg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("web.md");
        std::fs::write(&md, "![local](http://127.0.0.1:9/x.png)\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.image_from = typeset::adoc::ImageFrom::Web;
            this.open(md.clone());
            assert!(this.web_job.is_some());
            this.web_start(cx);
            assert!(this.web_job.is_none(), "the job was taken");
        });
        cx.executor().allow_parking();
        cx.run_until_parked();
        w.update(cx, |this, _cx| {
            assert!(this.notes.iter().any(|n| n.contains("127.0.0.1") && n.contains("リンクローカル")), "{:?}", this.notes);
            let p = this.doc.paragraphs().next().unwrap();
            assert_eq!(p.runs[0].text, "[図: local]");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An SVG that names a file is drawn without the file and the user is told once
    #[gpui::test]
    fn an_svg_that_names_a_file_is_noted(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("writer-svgnote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let svg = |inner: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="20">{inner}</svg>"#);
        std::fs::write(dir.join("ext.svg"), svg(r#"<image width="4" height="4" xlink:href="/etc/hostname"/>"#)).unwrap();
        std::fs::write(dir.join("plain.svg"), svg(r#"<rect width="4" height="4"/>"#)).unwrap();
        std::fs::write(dir.join("a.adoc"), "= T\n\nimage::ext.svg[]\n\nimage::plain.svg[]\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("a.adoc"));
            let n = this.notes.iter().filter(|n| n.as_ref() == ui::t!("svg_external_refused")).count();
            assert_eq!(n, 1, "{:?}", this.notes);
            assert!(this.doc.paragraphs().filter(|p| !p.images_new.is_empty()).all(|p| !p.images_new[0].bytes.is_empty()), "both SVGs are drawn");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pasted picture stands in the line at the caret and keeps the size it was copied with
    #[gpui::test]
    fn a_pasted_picture_stands_at_the_caret_with_its_own_size(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.ed = Editor::new("abcdef");
            this.relayout();
            let path = std::env::temp_dir().join("aiseed-office-test-paste.png");
            image::RgbaImage::new(10, 10).save(&path).expect("a picture");
            this.ed.move_to(3, false);
            this.insert_image_sized(&path, None, Some((40.0, 20.0)), true);
            let _ = std::fs::remove_file(&path);
            let p = this.doc.paragraphs().next().expect("a paragraph");
            let im = p.images_new.first().expect("the picture");
            assert_eq!(im.off, 3, "it stands after \"abc\"");
            assert_eq!((im.w_mm, im.h_mm), (40.0, 20.0), "its own size, not the pixels at 96 dpi");
            let bytes = im.bytes.clone();
            crate::keys::remember_copied(bytes.clone(), 40.0, 20.0);
            assert_eq!(crate::keys::copied_size(&bytes), Some((40.0, 20.0)));
            assert_eq!(crate::keys::copied_size(&[1, 2, 3]), None);
        });
    }

    /// Insert > Shape puts a real shape in the document: the docx and the odt it is saved as hold
    /// it as a preset shape (`a:prstGeom`, `draw:custom-shape`), and a docx reads it back as one
    #[gpui::test]
    fn an_inserted_shape_is_saved_as_a_shape(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.ed = Editor::new("one\ntwo");
            this.relayout();
            this.shape_image("wedgeRectCallout", "Callout", cx);
            this.shape_image("star5", "Star", cx);
            assert_eq!(this.doc.shapes.len(), 2);
            assert_eq!(this.doc.shapes[1].look.kind, "star5");
            let dir = std::env::temp_dir().join(format!("aiseed-office-shape-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let docx = dir.join("shape.docx");
            let odt = dir.join("shape.odt");
            this.save_to(docx.clone());
            this.save_to(odt.clone());
            let read = |p: &std::path::Path, part: &str| -> String {
                let mut z = zip::ZipArchive::new(std::fs::File::open(p).expect("saved")).expect("a zip");
                let mut s = String::new();
                std::io::Read::read_to_string(&mut z.by_name(part).expect("the part"), &mut s).unwrap();
                s
            };
            let d = read(&docx, "word/document.xml");
            assert!(d.contains("prst=\"star5\"") && d.contains("prst=\"wedgeRectCallout\""), "docx holds the preset shapes: {}", &d[d.len().saturating_sub(1500)..]);
            let o = read(&odt, "content.xml");
            assert!(o.contains("draw:custom-shape"), "odt holds custom shapes");
            if let Ok(out) = std::env::var("SHAPE_OUT") {
                std::fs::copy(&docx, format!("{out}/shape.docx")).unwrap();
                std::fs::copy(&odt, format!("{out}/shape.odt")).unwrap();
            }
            let (back, _) = ooxml::read(std::fs::File::open(&docx).unwrap()).expect("reads back");
            assert_eq!(back.shapes.len(), 2, "both come back as shapes");
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// A line dragged up and to the right is a flipped line: `a:xfrm flipV` in docx, mirrored in odt,
    /// and both come back flipped
    #[gpui::test]
    fn a_line_dragged_up_and_right_is_flipped(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.ed = Editor::new("one\ntwo");
            this.relayout();
            this.shape_draw = Some(("line".into(), "Line".into()));
            this.shape_draw_rect = Some((0, 30.0, 90.0, 80.0, 40.0, 0.0));
            this.shape_draw_release();
            assert!(this.doc.shapes[0].look.flip_v);
            // down and to the right is not flipped
            this.shape_draw = Some(("line".into(), "Line".into()));
            this.shape_draw_rect = Some((0, 30.0, 120.0, 80.0, 150.0, 0.0));
            this.shape_draw_release();
            assert!(!this.doc.shapes[1].look.flip_v);
            let dir = std::env::temp_dir().join(format!("aiseed-office-flip-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (docx, odt) = (dir.join("l.docx"), dir.join("l.odt"));
            this.save_to(docx.clone());
            this.save_to(odt.clone());
            let (d, _) = ooxml::read(std::fs::File::open(&docx).unwrap()).unwrap();
            assert_eq!(d.shapes.iter().map(|s| s.look.flip_v).collect::<Vec<_>>(), vec![true, false]);
            let (o, _) = odt::read(std::fs::File::open(&odt).unwrap()).unwrap();
            // odt shapes come back as anchored drawings in their paragraphs
            let anchors: Vec<String> = o.blocks.iter().filter_map(|b| match b { typeset::Block::Para(p) => Some(p.anchors.clone()), _ => None }).flatten().collect();
            assert_eq!(anchors.iter().filter(|a| a.contains("flipV=\"1\"")).count(), 1, "{anchors:?}");
            assert_eq!(anchors.len(), 2);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }
}

/// **The galleries of the list buttons** (Euro-Office's bullet, numbering and multilevel
/// libraries): a tile applies its preset to the paragraphs of the selection, and what is applied
/// is written to `numbering.xml` as ECMA-376 17.9 says and read back as the same list
#[cfg(test)]
mod list_gallery_tests {
    use crate::*;
    use typeset::{ListKind, PresetKind};

    fn writer(cx: &mut gpui::TestAppContext, text: &str) -> gpui::Entity<Writer> {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.view_only = false;
            this.set_doc(Document::plain(text));
        });
        w
    }

    /// `numbering.xml` and `document.xml` of the saved docx, and the document read back
    fn saved(this: &Writer) -> (String, String, Document) {
        use std::io::Read;
        let mut buf = Vec::new();
        ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(buf.clone())).unwrap();
        let mut part = |n: &str| {
            let mut s = String::new();
            if let Ok(mut f) = zip.by_name(n) {
                f.read_to_string(&mut s).unwrap();
            }
            s
        };
        let n = part("word/numbering.xml");
        let d = part("word/document.xml");
        let (back, _) = ooxml::read(std::io::Cursor::new(buf)).unwrap();
        (n, d, back)
    }

    /// The two styles of the Table of Contents gallery insert a table; the entry that removes it
    /// takes out exactly the paragraphs of the table. The links of the second style point at
    /// bookmarks of the headings and survive a docx round trip
    #[gpui::test]
    fn the_toc_gallery_inserts_two_styles_and_removes_only_the_table(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.native = false;
            this.view_only = false;
            this.set_doc(typeset::adoc::parse("= 題\n\n== 第1章\n\n本文1。\n\n== 第2章\n\n本文2。\n").expect("parse"));
            let others = |t: &Writer| -> Vec<String> {
                t.doc.paragraphs().filter(|p| !matches!(p.style, typeset::ParaStyle::Toc(_)))
                    .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect()
            };
            let before = others(this);
            // Style 1: heading, tab and page number
            this.choose_list("toc", "1", cx);
            let tocs: Vec<String> = this.doc.paragraphs().filter(|p| matches!(p.style, typeset::ParaStyle::Toc(_)))
                .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
            assert!(tocs.len() >= 2 && tocs.iter().all(|t| t.contains('\t')), "{tocs:?}");
            // Style 2 replaces the table: links, no page number
            this.choose_list("toc", "2", cx);
            let n = this.doc.paragraphs().filter(|p| matches!(p.style, typeset::ParaStyle::Toc(_))).count();
            assert_eq!(n, tocs.len(), "the table was put twice");
            for p in this.doc.paragraphs().filter(|p| matches!(p.style, typeset::ParaStyle::Toc(_))) {
                let r = &p.runs[0];
                assert!(!r.text.contains('\t'));
                let a = r.fmt.link_attrs.as_ref().and_then(|a| a.anchor.clone()).expect("anchor");
                assert!(this.doc.has_bookmark(&a), "no bookmark {a}");
            }
            let (_, doc_xml, back) = saved(this);
            assert!(doc_xml.contains("w:anchor=\"_Toc"), "the link is not written");
            assert!(back.has_bookmark(&this.doc.paragraphs().find(|p| matches!(p.style, typeset::ParaStyle::Toc(_))).unwrap().runs[0].fmt.link_attrs.as_ref().unwrap().anchor.clone().unwrap()));
            // Removal takes the table and nothing else
            this.choose_list("toc", "remove", cx);
            assert_eq!(this.doc.paragraphs().filter(|p| matches!(p.style, typeset::ParaStyle::Toc(_))).count(), 0);
            assert_eq!(others(this), before);
            assert_eq!(this.ed.text().split('\n').count(), this.doc.paragraphs().count(), "text and model differ");
        });
    }

    /// Each tile of the bullet gallery turns the selected paragraphs into a list with that mark;
    /// the first tile takes the list away again
    #[gpui::test]
    fn each_bullet_tile_applies_its_mark_to_the_selected_paragraphs(cx: &mut gpui::TestAppContext) {
        let w = writer(cx, "一\n二\n三");
        w.update(cx, |this, cx| {
            for preset in typeset::presets_of(PresetKind::Bullet) {
                this.ed.move_to(0, false);
                this.ed.move_to(this.ed.text().len(), true);
                this.run_cmd("sp-markers", cx);
                assert_eq!(this.open_list, Some("sp-markers"));
                this.choose_list("sp-markers", &preset.id.to_string(), cx);
                assert_eq!(this.open_list, None, "the gallery closes");
                for p in this.doc.paragraphs() {
                    assert_eq!(p.list, ListKind::Bullet);
                    assert_eq!(p.list_text.as_deref(), Some(preset.levels[0].text), "preset {}", preset.id);
                    assert_eq!(p.list_preset_id(), Some(preset.id), "the tile of the list is outlined");
                }
                let (n, d, back) = saved(this);
                assert!(n.contains(&format!(r#"<w:lvlText w:val="{}"/>"#, preset.levels[0].file_text)), "{n}");
                assert_eq!(d.matches("<w:numPr>").count(), 3, "{d}");
                assert!(back.paragraphs().all(|p| p.list_preset_id() == Some(preset.id)), "read back as the same list");
            }
            // With the caret in a list, none takes the whole list away (as Euro-Office does)
            this.ed.move_to(0, false);
            this.choose_list("sp-markers", "0", cx);
            let lists: Vec<ListKind> = this.doc.paragraphs().map(|p| p.list).collect();
            assert_eq!(lists, vec![ListKind::None, ListKind::None, ListKind::None], "none takes the whole list away");
        });
    }

    /// Each tile of the numbering gallery sets the number format and the text of its preset
    #[gpui::test]
    fn each_number_tile_applies_its_format(cx: &mut gpui::TestAppContext) {
        let w = writer(cx, "一\n二");
        w.update(cx, |this, cx| {
            for preset in typeset::presets_of(PresetKind::Number) {
                this.ed.move_to(0, false);
                this.ed.move_to(this.ed.text().len(), true);
                this.choose_list("sp-numbering", &preset.id.to_string(), cx);
                let l0 = preset.levels[0];
                let marks: Vec<String> = this.doc.paragraphs().map(|p| p.marker(1).unwrap_or_default()).collect();
                assert_eq!(marks[0], format!("{}{}", l0.fmt.text_of(2), &l0.text[2..]), "preset {}", preset.id);
                assert!(this.doc.paragraphs().all(|p| p.list == ListKind::Number && p.list_fmt == Some(l0.fmt)));
                let (n, _, back) = saved(this);
                assert!(n.contains(&format!(r#"<w:lvlText w:val="{}"/>"#, l0.text)), "{n}");
                assert!(back.paragraphs().all(|p| p.list_preset_id() == Some(preset.id)), "preset {} read back", preset.id);
            }
        });
    }

    /// A multilevel tile makes one list of nine levels: a paragraph that is moved a level deeper
    /// takes the mark of that level, and two applications are two lists
    #[gpui::test]
    fn a_multilevel_tile_gives_each_level_its_own_mark(cx: &mut gpui::TestAppContext) {
        let w = writer(cx, "章\n節\n章2\n間\n別の所");
        w.update(cx, |this, cx| {
            let article = typeset::presets_of(PresetKind::Multi).find(|p| p.levels[0].text == "Article %1.").unwrap();
            // The first three paragraphs
            let text = this.ed.text().to_string();
            this.ed.move_to(0, false);
            this.ed.move_to(text.find("間").unwrap() - 1, true);
            this.choose_list("sp-multilevels", &article.id.to_string(), cx);
            // The second paragraph is one level deeper
            this.ed.move_to(text.find("節").unwrap(), false);
            this.run_cmd("incoffset", cx);
            let ps: Vec<_> = this.doc.paragraphs().cloned().collect();
            assert!(ps[..3].iter().all(|p| p.list_preset_id() == Some(article.id)), "{ps:?}");
            assert_eq!(ps[1].indent, 1);
            assert_eq!(ps[3].list, ListKind::None, "outside the selection");
            assert_eq!(ps[4].list, ListKind::None, "outside the selection");
            // Another application, further down, is another list
            this.ed.move_to(text.find("別").unwrap(), false);
            this.choose_list("sp-multilevels", &article.id.to_string(), cx);
            let ids: Vec<Option<u32>> = this.doc.paragraphs().map(|p| p.list_id).collect();
            assert_eq!(ids[0], ids[1]);
            assert_eq!(ids[0], ids[2]);
            assert_ne!(ids[0], ids[4], "a new list starts, so its numbers start again");
            // A paragraph just under the list joins it (the numbers go on)
            this.ed.move_to(text.find("間").unwrap(), false);
            this.choose_list("sp-multilevels", &article.id.to_string(), cx);
            let ids: Vec<Option<u32>> = this.doc.paragraphs().map(|p| p.list_id).collect();
            assert_eq!(ids[3], ids[2], "the list above goes on");
            let (n, d, back) = saved(this);
            assert_eq!(n.matches("<w:abstractNum ").count(), 4, "two default definitions and one for each list: {n}");
            assert!(n.contains(r#"<w:lvlText w:val="Section %1.%2"/>"#), "{n}");
            assert!(d.contains(r#"<w:ilvl w:val="1"/>"#), "the level is written: {d}");
            let b: Vec<_> = back.paragraphs().collect();
            assert_eq!(b[1].list_level.map(|l| l.level), Some(1));
            assert_eq!(b[0].list_id, b[1].list_id);
            assert_ne!(b[0].list_id, b[4].list_id);
        });
    }

    /// Only the tile of the gallery's own kind is outlined, and "none" while the cursor is in no list
    #[gpui::test]
    fn the_tile_of_the_current_list_is_the_one_outlined(cx: &mut gpui::TestAppContext) {
        let w = writer(cx, "一");
        w.update(cx, |this, cx| {
            this.ed.move_to(0, false);
            assert_eq!(this.gallery_current(PresetKind::Bullet), Some(0));
            this.choose_list("sp-markers", "3", cx);
            assert_eq!(this.gallery_current(PresetKind::Bullet), Some(3));
            assert_eq!(this.gallery_current(PresetKind::Number), None, "a bullet is no tile of the numbering gallery");
            // The keyboard walks the same tiles the gallery draws
            assert_eq!(this.list_items("sp-markers").len(), 9, "none and eight bullets");
            assert_eq!(this.list_items("sp-numbering").len(), 8, "none and seven numbers");
            assert_eq!(this.list_items("sp-multilevels").len(), 8, "none and seven multilevel lists");
        });
    }
}

#[cfg(test)]
mod symbol_window_tests {
    use crate::*;
    use face::symbols::{Area, Ev};
    use ui::symboldlg::Host;

    fn writer(cx: &mut gpui::TestAppContext, text: &str) -> gpui::Entity<Writer> {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.view_only = false;
            this.set_doc(Document::plain(text));
        });
        w
    }

    /// The ribbon button lists 25 quick cells and "More symbols"; the item opens the window,
    /// which is not modal and cannot be opened twice.
    #[gpui::test]
    fn the_symbol_button_opens_the_quick_menu_and_more_symbols_opens_the_window(cx: &mut gpui::TestAppContext) {
        let w = writer(cx, "abc");
        w.update(cx, |this, cx| {
            this.run_cmd("inssymbol", cx);
            assert_eq!(this.open_list, Some("inssymbol"));
            assert_eq!(this.sym_quick.len(), 25);
            assert_eq!(this.list_items("inssymbol").len(), 26, "25 cells and the item More symbols");
            this.sym_event(Ev::More, cx);
            assert!(this.open_list.is_none(), "the menu closes");
            let first = this.sym.as_ref().map(|s| (s.dlg.shortcuts, s.dlg.cols(), s.dlg.rows())).expect("the window is open");
            assert_eq!(first, (true, 13, 4), "writer has the shortcut column");
            assert!(!this.dialog_open(), "the window is not modal");
            this.open_symbol_window();
            assert!(this.sym.is_some());
        });
    }

    /// A double-click inserts 〒 with the chosen font, the window stays open and Undo takes the
    /// symbol back in one step. A special character takes the font of the text.
    #[gpui::test]
    fn a_double_click_inserts_with_the_chosen_font_and_special_characters_take_none(cx: &mut gpui::TestAppContext) {
        let w = writer(cx, "abc");
        w.update(cx, |this, cx| {
            let fonts = ui::symboldlg::font_names();
            let Some(font) = fonts.iter().find(|n| ui::symboldlg::codes_of(n).binary_search(&0x3012).is_ok()).cloned() else { return };
            this.ed.move_to(3, false);
            this.open_symbol_window();
            this.sym_event(Ev::PickFont(font.clone()), cx);
            let i = this.sym.as_ref().unwrap().dlg.glyphs.index_of(0x3012).expect("the font has it");
            this.sym_event(Ev::Cell(Area::Grid, i, 1000), cx);
            this.sym_event(Ev::Cell(Area::Grid, i, 1100), cx);
            assert_eq!(this.ed.text(), "abc〒");
            assert_eq!(this.doc.font_at(5..6).as_deref(), Some(font.as_str()), "the run has the chosen font");
            assert!(this.sym.is_some(), "the window stays open");
            // The special tab: no-break space at the start of the text, where no run has the font;
            // the character takes the font the caret has, none of its own
            this.ed.move_to(0, false);
            this.sym_event(Ev::Tab(true), cx);
            this.sym_event(Ev::Special(6, 2000), cx);
            this.sym_event(Ev::Special(6, 2100), cx);
            assert_eq!(this.ed.text(), "\u{A0}abc〒");
            assert_eq!(this.doc.font_at(1..2), None, "a special character has no font of its own");
            // Undo removes the last insert in one step
            this.sym.as_mut().unwrap().focus = crate::symbols::F_DOC;
            this.undo_step();
            assert_eq!(this.ed.text(), "abc〒", "the last insert is taken back in one step");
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
        let c = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let dir = std::env::temp_dir().join(format!("writer-sign-ask-{}", std::process::id()));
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
            let st = crate::rpc::handle(this, r#"{"cmd":"ui_state"}"#);
            assert!(st.contains("\"msg_box\"") && st.contains("\"yes_no\":true"), "{st}");
            let r = crate::rpc::handle(this, r#"{"cmd":"press","id":"msg-no"}"#);
            assert!(r.contains("true"), "{r}");
            this.run_pressed("msg-no", cx);
            assert!(this.msg_box.is_none());
            // With no question open, the answer ids are refused
            let r = crate::rpc::handle(this, r#"{"cmd":"press","id":"msg-yes"}"#);
            assert!(r.contains("no question"), "{r}");
            this.run_cmd("prot-sign", cx);
            crate::rpc::handle(this, r#"{"cmd":"press","id":"msg-yes"}"#);
            this.run_pressed("msg-yes", cx);
            assert_eq!(ops::check_signature(&f).unwrap(), ops::SigState::Mine);
            // Answering with no window open does nothing
            this.answer_msg(true);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod recover_password_tests {
    use crate::*;

    const TEXT: &str = "= 報告\n\n秘密の受注は3件。\n";

    /// The copy of a password-protected document does not hold the text in the clear
    /// and gives the same text back with the password; without a password it is the
    /// plain text.
    #[test]
    fn the_copy_of_a_protected_document_is_encrypted_with_its_password() {
        let enc = Writer::recover_bytes(TEXT.as_bytes().to_vec(), Some("pw1")).expect("not written");
        assert!(ooxml::crypt::is_encrypted(&enc));
        assert!(
            !enc.windows("秘密".len()).any(|w| w == "秘密".as_bytes()),
            "the text is in the copy in the clear"
        );
        assert!(ooxml::crypt::decrypt(&enc, "other").is_err(), "a wrong password opens the copy");
        assert_eq!(ooxml::crypt::decrypt(&enc, "pw1").unwrap(), TEXT.as_bytes());
        assert_eq!(Writer::recover_bytes(TEXT.as_bytes().to_vec(), None).unwrap(), TEXT.as_bytes());
    }

    /// The password is read at each write: adding one makes the next copy encrypted,
    /// removing it makes the next copy plain.
    #[gpui::test]
    fn the_next_copy_follows_the_password_of_the_moment(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-recover-pw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let orig = dir.join("pw-follow.adoc");
        std::fs::write(&orig, TEXT).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(Some(orig.clone()), cx)));
        // After Writer::new: the test home is settled there
        let rp = crate::io::backup_path(Some(&orig), "adoc");
        w.update(cx, |this, cx| {
            this.dirty = true;
            this.write_recover(cx);
        });
        cx.run_until_parked();
        let bytes = std::fs::read(&rp).expect("no copy");
        assert!(!ooxml::crypt::is_encrypted(&bytes));
        assert!(String::from_utf8_lossy(&bytes).contains("秘密の受注"), "the plain copy lacks the text");

        w.update(cx, |this, cx| {
            this.encrypt_pw = Some("pw2".into());
            this.write_recover(cx);
        });
        cx.run_until_parked();
        let bytes = std::fs::read(&rp).unwrap();
        assert!(ooxml::crypt::is_encrypted(&bytes), "a password was added but the copy is plain");
        let plain = String::from_utf8(ooxml::crypt::decrypt(&bytes, "pw2").unwrap()).unwrap();
        assert!(plain.contains("秘密の受注"));

        w.update(cx, |this, cx| {
            this.encrypt_pw = None;
            this.write_recover(cx);
        });
        cx.run_until_parked();
        assert!(!ooxml::crypt::is_encrypted(&std::fs::read(&rp).unwrap()), "the password was removed but the copy is encrypted");
        w.update(cx, |this, _| this.drop_recover());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The copy of a docx, an odt and a Markdown document is in the format of the document, and
    /// what is recovered has its looks. Saving takes every copy away, also the one that was
    /// written before the document had a name
    #[gpui::test]
    fn the_copy_keeps_the_looks_of_the_document(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-recover-looks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["docx", "odt", "md"] {
            let orig = dir.join(format!("見た目.{ext}"));
            let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
            w.update(cx, |this, _| {
                if ext == "md" { this.make_md() } else { this.make_docx() }
                let mut p = typeset::Document::plain("大きい字").paragraphs().next().unwrap().clone();
                p.runs[0].fmt.bold = true;
                if ext != "md" {
                    p.runs[0].size_pt = Some(23.0);
                    p.runs[0].fmt.color = Some("C00000".into());
                }
                this.doc.blocks = vec![typeset::Block::Para(p)];
                this.retarget_fresh(Target::Body);
                this.dirty = true;
                this.odt_source = ext == "odt";
            });
            w.update(cx, |this, cx| this.write_recover(cx));
            cx.run_until_parked();
            let untitled = crate::io::backup_path(None, ext);
            assert!(untitled.exists(), "{ext}: no copy");
            w.update(cx, |this, _| {
                assert!(this.own_recover_copies().contains(&untitled));
                this.save_to(orig.clone());
            });
            assert!(!untitled.exists(), "{ext}: the copy without a name stays after the save");
            w.update(cx, |this, cx| {
                this.dirty = true;
                this.write_recover(cx);
            });
            cx.run_until_parked();
            let copy = crate::io::backup_path(Some(&orig), ext);
            assert!(copy.exists(), "{ext}: no copy");
            let again = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
            again.update(cx, |this, _| {
                this.open_recover(copy.clone(), orig.to_string_lossy().into());
                assert!(this.path.is_none() && this.dirty, "{ext}: {}", this.status);
                let r = this.doc.paragraphs().next().unwrap().runs[0].clone();
                assert_eq!((r.text.as_str(), r.fmt.bold), ("大きい字", true), "{ext}");
                if ext != "md" {
                    assert_eq!((r.size_pt, r.fmt.color.as_deref()), (Some(23.0), Some("C00000")), "{ext}");
                }
                assert_eq!(this.is_new_md(), ext == "md");
                let to = dir.join(format!("戻した.{ext}"));
                this.save_to(to.clone());
                assert!(to.exists() && !this.dirty, "{ext}: {}", this.status);
                assert!(!copy.exists(), "{ext}: the copy stays");
                if ext == "docx" {
                    // The styles of the file came along
                    let (back, _) = ooxml::read(std::io::Cursor::new(std::fs::read(&to).unwrap())).unwrap();
                    assert_eq!(back.styles.len(), this.doc.styles.len());
                }
            });
            w.update(cx, |this, _| this.drop_recover());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The copy a document was recovered from stays until the document is saved. A document
    /// opened afterwards in the same tab does not take the copy with it.
    #[gpui::test]
    fn the_copy_goes_when_the_recovered_document_is_saved(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-recover-gone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (stale, other) = (dir.join("stale.adoc"), dir.join("other.adoc"));
        std::fs::write(&stale, "控えの本文\n").unwrap();
        std::fs::write(stale.with_extension("path"), "/どこか/原本.adoc").unwrap();
        std::fs::write(&other, "別の文書\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open_recover(stale.clone(), "/どこか/原本.adoc".into());
            assert!(this.path.is_none() && this.dirty);
            assert_eq!(this.recovered_from.as_ref(), Some(&stale));
            assert!(stale.exists(), "the copy went before the document was saved");

            this.dirty = false;
            this.open(other.clone());
            this.drop_recover();
            assert!(stale.exists(), "another document removed the copy");

            this.dirty = false;
            this.open_recover(stale.clone(), "/どこか/原本.adoc".into());
            this.path = Some(dir.join("名前.adoc"));
            this.drop_recover();
            assert!(!stale.exists() && !stale.with_extension("path").exists(), "the copy stays after the save");
            assert!(this.recovered_from.is_none());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Restoring an encrypted copy asks for the password in the panel that opens a
    /// protected file. A wrong password and a cancel leave the copy where it is; the
    /// right one opens an unnamed document that keeps the password.
    #[gpui::test]
    fn restoring_an_encrypted_copy_asks_for_the_password(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-recover-pw2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("stale-pw.adoc");
        std::fs::write(&stale, Writer::recover_bytes(TEXT.as_bytes().to_vec(), Some("pw3")).unwrap()).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open_recover(stale.clone(), "/どこか/原本.adoc".into());
            assert!(this.pw_open, "the password is not asked");
            assert!(this.pw_recover.is_some());

            // A wrong password: asked again, the copy stays
            this.pw_ed = Editor::new("bad");
            this.pw_commit();
            assert!(stale.exists(), "the copy was removed");
            assert!(this.pw_open, "not asked again");
            assert!(this.pw_recover.is_some() && this.pw_pending.is_some());
            assert!(this.encrypt_pw.is_none());

            // The right password
            this.pw_ed = Editor::new("pw3");
            this.pw_commit();
            assert!(!this.pw_open);
            assert!(this.doc.body_text().contains("秘密の受注"), "{}", this.doc.body_text());
            assert!(this.path.is_none(), "the copy was taken for the original");
            assert!(this.dirty);
            assert_eq!(this.encrypt_pw.as_deref(), Some("pw3"), "the password is not kept");
            assert!(this.pw_recover.is_none());
            assert!(stale.exists());

            // Cancel: the copy stays (the panel is closed as Esc closes it)
            this.open_recover(stale.clone(), "/どこか/原本.adoc".into());
            assert!(this.pw_open);
            this.pw_open = false;
            this.pw_pending = None;
            this.pw_recover = None;
            assert!(stale.exists(), "the copy was removed");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod trusted_folder_rows_tests {
    use crate::*;

    /// The Advanced settings list the trusted folders, and the button of a row takes the
    /// trust of that folder away.
    #[gpui::test]
    fn a_trusted_folder_is_listed_and_its_button_removes_the_trust(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        assert!(
            pyrun::config_dir().starts_with(std::env::temp_dir()),
            "the trust list would be written outside the temp folder: {}",
            pyrun::config_dir().display()
        );
        let dir = std::env::temp_dir().join(format!("ow-trust-row-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        pyrun::trust::trust(&dir).unwrap();
        let id = format!("{}{}", ui::filemenu::UNTRUST_PREFIX, dir.display());
        w.update(cx, |this, cx| {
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
}

#[cfg(test)]
mod proofing_rows_tests {
    use crate::*;

    fn is_on(this: &Writer, id: &str) -> bool {
        this.option_rows()
            .iter()
            .flat_map(|r| r.cells.iter())
            .find_map(|c| match c {
                ui::filemenu::OptCell::Check { id: got, on } if got == id => Some(*on),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no check box {id}"))
    }

    /// The Advanced settings list the kinds of Japanese proofreading that can be switched off.
    /// The conversion check starts off (it misfires on real documents) and the others on.
    #[gpui::test]
    fn the_kinds_of_japanese_proofreading_are_boxes_of_the_advanced_settings(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            assert!(is_on(this, "set-proof:kokuyo"));
            assert!(is_on(this, "set-proof:grammar"));
            assert!(!is_on(this, "set-proof:conversion"));
            this.option_click("set-proof:kokuyo", cx);
            assert!(!is_on(this, "set-proof:kokuyo"));
            assert!(!this.checker.is_on(ui::check::Kind::Kokuyo));
            this.option_click("set-proof:conversion", cx);
            assert!(is_on(this, "set-proof:conversion"));
        });
    }
}

/// A `table::` line in a text document (docs/design/large-table.ja.adoc, step 9): the rows come
/// from the Parquet file when the document is opened, the table is not edited, and saving as
/// `.adoc` writes the line again
#[cfg(test)]
mod external_table_tests {
    use crate::*;
    use book::{ColumnSpec, ColumnValues, DataTable};

    fn parquet(dir: &std::path::Path, name: &str, rows: usize) {
        let t = DataTable::from_columns(vec![
            ColumnSpec::new("品名", ColumnValues::Text((0..rows).map(|i| Some(format!("品{i}"))).collect())),
            ColumnSpec::new("数量", ColumnValues::Number((0..rows).map(|i| Some(i as f64)).collect())),
        ])
        .unwrap();
        let mut out = Vec::new();
        pivot::parquet::write(&t, false, &mut out).unwrap();
        std::fs::write(dir.join(name), out).unwrap();
    }

    fn text(c: &typeset::Cellbox) -> String {
        c.paragraphs.iter().flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect()
    }

    #[gpui::test]
    fn the_rows_are_read_and_not_edited_and_saving_writes_the_line(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-ext-table-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        parquet(&dir, "売上.parquet", 300);
        let src = "= 報告\n\n前の文です。\n\ntable::売上.parquet[]\n\n後の文です。\n";
        let path = dir.join("報告.adoc");
        std::fs::write(&path, src).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            assert!(this.notes.is_empty(), "{:?}", this.notes);
            let t = this.doc.tables().next().expect("no table");
            assert_eq!(t.rows.len(), 202, "the header, 200 rows and the line");
            assert_eq!(text(&t.rows[0][1]), "数量");
            assert_eq!(text(&t.rows[201][0]), "全 300 行のうち 200 行を表示しています");
            // Typing in a cell is taken back, and the status bar says why
            this.switch_target(Target::Cell { table: 0, row: 1, col: 0 });
            ui::handler::replace(this, None, "字");
            let t = this.doc.tables().next().unwrap();
            assert_eq!(text(&t.rows[1][0]), "品0", "typing changed the table");
            assert_eq!(this.ed.text(), "品0");
            assert_eq!(this.status.to_string(), ui::tf!("table_file_read_only", "売上.parquet"));
            // Rows and columns are not added or deleted, and the formatting is refused
            this.status = Default::default();
            this.table_add_row(true);
            this.table_add_col(true);
            this.table_del_row();
            this.table_del_col();
            this.toggle(|f| f.bold = true);
            let t = this.doc.tables().next().unwrap();
            assert_eq!((t.rows.len(), t.rows[1].len()), (202, 2));
            assert!(!t.rows[1][0].paragraphs[0].runs.iter().any(|r| r.fmt.bold));
            assert_eq!(this.status.to_string(), ui::tf!("table_file_read_only", "売上.parquet"));
            // Saving as adoc writes the line and not the rows; the Parquet file is as it was
            let before = std::fs::read(dir.join("売上.parquet")).unwrap();
            let out = dir.join("出力.adoc");
            this.save_adoc_to(&out).expect("save");
            assert_eq!(std::fs::read_to_string(&out).unwrap(), src);
            assert_eq!(std::fs::read(dir.join("売上.parquet")).unwrap(), before);
            // The document opened beside its text has pages that show the rows too
            this.code_open = true;
            this.open(path.clone());
            assert!(this.code.is_some(), "not opened as text");
            let pv = crate::code::make_pages(this.job_now().expect("parses")).expect("pages");
            let words: String = pv.pages.iter().flat_map(|(l, _)| l.pieces.iter().map(|p| p.text.as_str())).collect();
            assert!(words.contains("品199") && !words.contains("品200"), "the rows are not on the pages");
            assert!(words.contains("全300行のうち200行を表示しています") || words.contains("300"), "{words}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_missing_file_is_one_row_and_a_note(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-ext-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("報告.adoc");
        std::fs::write(&path, "= 報告\n\ntable::無い.parquet[]\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(path.clone());
            let t = this.doc.tables().next().expect("no table");
            assert_eq!(t.rows.len(), 1);
            assert_eq!(text(&t.rows[0][0]), "ファイルがありません: 無い.parquet");
            assert!(this.notes.iter().any(|n| n.contains("ファイルがありません: 無い.parquet")), "{:?}", this.notes);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A paragraph of too many format changes is saved as text and the status bar says it; a
    /// long table is said too
    #[gpui::test]
    fn saving_says_what_was_written_as_text_or_kept_long(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-ext-long-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let many: String = (0..1100).map(|i| if i % 2 == 1 { "*a* ".to_string() } else { "b ".to_string() }).collect();
        let mut table = String::from("|===\n|番号 |品\n\n");
        for i in 0..181 {
            table.push_str(&format!("|{i} |x\n"));
        }
        table.push_str("|===\n");
        let a = dir.join("長い.adoc");
        std::fs::write(&a, format!("= 報告\n\n{many}\n\n{table}")).unwrap();
        let b = dir.join("短い.adoc");
        std::fs::write(&b, "= 報告\n\n本文です。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(a.clone());
            // The notes come from the generator: blocks that were not changed are written as they
            // were and need none, so the source is not kept here
            this.doc.keep = None;
            let out = dir.join("out.adoc");
            this.save_to(out.clone());
            let want = Writer::adoc_save_notice(&typeset::adoc::WriteNotes {
                text_only_paragraphs: 1,
                long_tables: vec![(String::new(), 181)],
            });
            assert!(!want.is_empty() && this.status.contains(&want), "{}", this.status);
            assert!(!std::fs::read_to_string(&out).unwrap().contains("*a*"), "the formatting was written");
            this.open(b.clone());
            this.save_to(dir.join("out2.adoc"));
            assert!(!this.status.contains(&want), "{}", this.status);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn the_ruby_box_starts_with_the_dictionarys_reading(cx: &mut gpui::TestAppContext) {
        let Some(_) = lang::ja::yomi::global() else {
            eprintln!("the reading dictionary is not installed: skipped");
            return;
        };
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.set_doc(Document::plain("確認者"));
            this.ed.select_all();
            this.run_cmd("ruby", cx);
            assert!(this.rb_open);
            assert_eq!(this.rb_ed.text(), "かくにんしゃ");
        });
    }
}

#[cfg(test)]
mod incremental_layout_tests {
    use crate::*;

    fn long_adoc(chapters: usize) -> String {
        let mut s = String::from("= 長い文書\n\n");
        for c in 0..chapters {
            s += &format!("== 第{}章 見出し\n\n", c + 1);
            for p in 0..6 {
                s += &format!("段落{c}-{p}です。日本語の文章がここに入り、行を折り返すだけの長さがあります。English words are mixed in to make the line longer than one line of the page.\n\n");
            }
            s += "* 項目その1\n* 項目その2\n** 入れ子の項目\n\n. 手順1\n. 手順2\n\n";
            s += "|===\n|名前 |値\n\n|甲 |1\n|乙 |2\n|===\n\nNOTE: 註記の段落です。\n\n";
        }
        s
    }

    fn shape(w: &Writer) -> Vec<(String, i32, usize)> {
        w.page
            .lines
            .iter()
            .map(|l| (l.cells.iter().map(|c| c.ch).collect::<String>(), (l.y_mm * 100.0).round() as i32, l.byte0))
            .collect()
    }

    /// A key that lays out the blocks around the edit gives the same lines as a layout of the
    /// whole document: typing, Enter, a join, a list item, a table cell and a heading
    #[gpui::test]
    fn an_incremental_layout_equals_the_full_layout(cx: &mut gpui::TestAppContext) {
        let a = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let b = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let doc0 = typeset::adoc::parse(&long_adoc(20)).expect("parse");
        a.update(cx, |this, _| {
            this.set_doc(doc0.clone());
            assert!(this.lay_cache.is_some(), "the first layout leaves nothing to build on");
        });
        let body = doc0.body_text();
        let find = |needle: &str, nth: usize| body.match_indices(needle).nth(nth).map(|(i, _)| i).expect(needle);
        let edits: Vec<(&str, usize, usize, &str)> = vec![
            ("type", find("段落10-2です", 0) + 3, 0, "あ"),
            ("type latin", find("English words", 40) + 5, 0, "x"),
            ("enter", find("段落12-1です", 0) + 9, 0, "\n"),
            ("join", find("段落14-3です", 0) - 1, 1, ""),
            ("list item", find("項目その2", 7) + 3, 0, "い"),
            ("numbered item", find("手順2", 5) + 1, 0, "う"),
            ("heading", find("見出し", 12) + 3, 0, "お"),
            ("heading enter", find("見出し", 3) + 9, 0, "\n"),
            ("note", find("註記の段落", 4) + 3, 0, "か"),
        ];
        let mut last = doc0.body_text();
        for (name, at, del, put) in edits {
            // Edits after one another change the text the offsets were taken from, so each
            // one is found again in the text now
            let mut t = last.clone();
            let shift = t.len() as isize - body.len() as isize;
            let mut at = ((at as isize) + shift).clamp(0, t.len() as isize) as usize;
            while !t.is_char_boundary(at) {
                at -= 1;
            }
            let mut end = (at + del).min(t.len());
            while !t.is_char_boundary(end) {
                end += 1;
            }
            t.replace_range(at..end, put);
            last = t.clone();
            let (got, runs) = a.update(cx, |this, _| {
                this.ed = Editor::new(&t);
                this.relayout();
                (shape(this), this.lay_incremental_runs)
            });
            // The document after the key, laid out in full (nothing to build on)
            let doc_a = a.read_with(cx, |w, _| w.doc.clone());
            let want = b.update(cx, |this, _| {
                this.doc = doc_a;
                this.ed = Editor::new(&t);
                this.lay_cache = None;
                this.relayout();
                shape(this)
            });
            assert_eq!(got.len(), want.len(), "{name}: the number of lines");
            for (i, (g, w)) in got.iter().zip(&want).enumerate() {
                assert_eq!(g, w, "{name}: line {i}");
            }
            assert!(runs > 0, "{name}: the layout was not incremental");
        }
        // A letter typed in a cell of a table
        let before = a.update(cx, |this, _| this.lay_incremental_runs);
        let edit_cell = |d: &mut typeset::Document| {
            let t = d.blocks.iter_mut().filter_map(|b| if let typeset::Block::Table(t) = b { Some(t) } else { None }).nth(7).expect("table");
            let p = &mut t.rows[2][0].paragraphs[0];
            p.runs[0].text.push('え');
        };
        let got = a.update(cx, |this, _| {
            edit_cell(&mut this.doc);
            this.relayout();
            shape(this)
        });
        let doc_now = a.read_with(cx, |w, _| w.doc.clone());
        let want = b.update(cx, |this, _| {
            this.doc = doc_now;
            this.lay_cache = None;
            this.relayout();
            shape(this)
        });
        assert_eq!(got, want, "a letter in a table cell");
        assert!(a.update(cx, |this, _| this.lay_incremental_runs) > before, "the table cell was not laid out incrementally");
        let runs = a.update(cx, |this, _| this.lay_incremental_runs);
        assert!(runs >= 8, "only {runs} of the keys were laid out incrementally");
    }

    /// What a key leaves for the pages (the pagination the pages are made from, the pages and
    /// the face chosen from the scripts of the blocks) is what a layout of the whole document
    /// leaves
    #[gpui::test]
    fn the_pages_after_a_key_are_the_pages_of_a_full_layout(cx: &mut gpui::TestAppContext) {
        let a = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let b = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        // A paragraph in Cyrillic is the only text that needs a face for that script
        let mut text = long_adoc(12);
        text += "\nТолько здесь кириллица.\n\n";
        let doc0 = typeset::adoc::parse(&text).expect("parse");
        a.update(cx, |this, _| {
            this.set_doc(doc0.clone());
        });
        let state = |w: &mut Writer| {
            let src = w.page_src.as_ref().expect("page source");
            let (paper, pn) = src.pagination.clone().expect("the pagination of the pages");
            assert!(paper == paper::Paper::from_page(&src.page), "the pagination is for another paper");
            let whole = paper::paginate_full(&src.sheet, paper);
            assert_eq!((&pn.pages, &pn.offsets, &pn.starts, &pn.header_h), (&whole.pages, &whole.offsets, &whole.starts, &whole.header_h), "the shared pagination is not the one of the sheet");
            let leaves = paper::page_leaves(src).expect("leaves");
            // What each page draws, as numbers: the lines of an incremental layout are put where
            // the sum of the heights puts them, which can differ from a layout of the whole in
            // the last bits of a number, so the numbers are compared with a tolerance
            let mut prints: Vec<(String, [f32; 4])> = Vec::new();
            for (i, l) in leaves.iter().enumerate() {
                prints.push((format!("page {i} {} {} {}", l.pieces.len(), l.rules.len(), l.fills.len()), [0.0; 4]));
                for p in &l.pieces {
                    prints.push((format!("piece {} {} {} {}", p.text, p.color.clone().unwrap_or_default(), p.bold, p.font), [p.x_mm, p.y_mm, p.size_pt, p.w_mm]));
                }
                for r in &l.rules {
                    prints.push(("rule".into(), [r.x1_mm, r.y1_mm, r.x2_mm, r.y2_mm]));
                }
                for f in &l.fills {
                    prints.push(("fill".into(), [f.x_mm, f.y_mm, f.w_mm, f.h_mm]));
                }
            }
            ((w.font_name.to_string(), w.header_lines.len()), (w.page_offsets.clone(), w.page_starts.clone()), prints)
        };
        let body = doc0.body_text();
        let at = body.find("段落5-2です").expect("paragraph");
        let cyr = body.find("Только").expect("cyrillic");
        let mut last = body.clone();
        let mut edits: Vec<(&str, usize, usize, &str)> = vec![("type", at + 3, 0, "あ"), ("enter", at + 9, 0, "\n")];
        // Taking the only Cyrillic text away changes the scripts the face has to cover
        edits.push(("cyrillic gone", cyr, "Только здесь кириллица.".len(), "x"));
        for (name, at, del, put) in edits {
            let mut t = last.clone();
            let shift = t.len() as isize - body.len() as isize;
            let mut at = (at as isize + if name == "cyrillic gone" { shift } else { 0 }).clamp(0, t.len() as isize) as usize;
            while !t.is_char_boundary(at) {
                at -= 1;
            }
            let end = (at + del).min(t.len());
            t.replace_range(at..end, put);
            last = t.clone();
            let got = a.update(cx, |this, _| {
                this.ed = Editor::new(&t);
                this.relayout();
                state(this)
            });
            let doc_a = a.read_with(cx, |w, _| w.doc.clone());
            let want = b.update(cx, |this, _| {
                this.doc = doc_a;
                this.ed = Editor::new(&t);
                this.lay_cache = None;
                this.relayout();
                state(this)
            });
            assert_eq!(got.0, want.0, "{name}");
            let near = |x: &[f32], y: &[f32]| x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p == q || (p - q).abs() < 0.001);
            assert!(near(&got.1 .0, &want.1 .0) && near(&got.1 .1, &want.1 .1), "{name}: the pages start in other places");
            assert_eq!(got.2.len(), want.2.len(), "{name}: what the pages draw");
            for (i, (g, w)) in got.2.iter().zip(&want.2).enumerate() {
                assert!(g.0 == w.0 && near(&g.1, &w.1), "{name}: item {i} of the pages: {g:?} {w:?}");
            }
        }
        assert!(a.update(cx, |this, _| this.lay_incremental_runs) >= 2, "the keys were not laid out incrementally");
    }

    /// A key that moves the lines of a page is drawn for the rows in view first; the page drawn
    /// whole after it is the page a fresh drawing gives, and the rows in view were right
    #[gpui::test]
    fn a_page_moved_by_a_key_is_drawn_for_the_rows_in_view_and_then_whole(cx: &mut gpui::TestAppContext) {
        let a = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let b = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let doc0 = typeset::adoc::parse(&long_adoc(6)).expect("parse");
        let w_ratio = 1.0;
        let bytes = |p: &std::sync::Arc<gpui::RenderImage>| p.as_bytes(0).expect("bytes").to_vec();
        // Pages stacked, as a docx is shown
        for w in [&a, &b] {
            w.update(cx, |this, _| this.native = false);
        }
        a.update(cx, |this, _| {
            this.set_doc(doc0.clone());
            // The pages are drawn once, as they are before the key
            for k in 0..this.page_tops.len().min(8) {
                this.page_picture(k, w_ratio, false).expect("picture");
            }
        });
        let body = doc0.body_text();
        let at = body.find("段落1-2です").expect("paragraph") + 9;
        let mut t = body.clone();
        t.insert(at, '\n');
        t.insert_str(at + 1, "足した段落です。");
        let (rows_pic, row_len, k) = a.update(cx, |this, _| {
            this.ed = Editor::new(&t);
            this.relayout();
            // The page the paragraph is on
            let y = this.page.lines.iter().find(|l| l.byte0 >= at).map_or(0.0, |l| l.y_mm);
            let k = (0..this.page_starts.len()).rposition(|k| this.page_starts[k] <= y).unwrap_or(0);
            let (pic, _, _) = this.page_picture_rows(k, w_ratio, false, Some((100.0, 160.0))).expect("picture");
            (bytes(&pic), pic.size(0).width.0 as usize * 4, k)
        });
        let (stale, whole) = a.update(cx, |this, _| {
            let stale = this.pic_stale;
            this.pic_stale = false;
            let (pic, _, _) = this.page_picture(k, w_ratio, false).expect("picture");
            (stale, bytes(&pic))
        });
        let doc_a = a.read_with(cx, |w, _| w.doc.clone());
        let want = b.update(cx, |this, _| {
            this.doc = doc_a;
            this.ed = Editor::new(&t);
            this.lay_cache = None;
            this.relayout();
            let (pic, _, _) = this.page_picture(k, w_ratio, false).expect("picture");
            bytes(&pic)
        });
        assert!(stale, "the page was not left to be drawn whole");
        assert!(whole == want, "the page drawn whole after the rows in view is not a fresh drawing");
        for y in 100..160usize {
            assert!(rows_pic[y * row_len..(y + 1) * row_len] == want[y * row_len..(y + 1) * row_len], "row {y} in view differs");
        }
    }
}

/// Every ready button of the ribbon, and every pick of the lists they open, is one step of undo:
/// if the command changed the saved form of the document, one Ctrl+Z gives the document as it
/// was and one Ctrl+Y brings the change back
#[cfg(test)]
mod undo_every_command_tests {
    use crate::*;

    /// Buttons that open a window, a file or something outside the document, or that the
    /// test cannot press twice
    const SKIP: &[&str] = &[
        "open", "save", "pdf", "plug-macros", "insimage", "text-from-file", "inschart", "insequation",
        "macros-record", "print", "terminal",
    ];

    fn saved(w: &Writer) -> String {
        let xml = ooxml::write_document_xml(&w.doc_for_save(None));
        let mut out = String::new();
        let mut rest = xml.as_str();
        while let Some(i) = rest.find(" w:id=\"") {
            out.push_str(&rest[..i]);
            let tail = &rest[i + 7..];
            rest = &tail[tail.find('"').map_or(0, |j| j + 1)..];
        }
        out.push_str(rest);
        out
    }

    /// A heading, a paragraph, a bullet list and a table, as a docx would bring them
    fn base() -> Document {
        let src = "= The title\n\n== A heading\n\nA paragraph of plain words.\n\n* one\n* two\n\n|===\n|a |b\n|c |d\n|===\n\nThe last paragraph.\n";
        let d = typeset::adoc::parse(src).expect("parses");
        let mut buf = Vec::new();
        ooxml::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        ooxml::read(std::io::Cursor::new(&buf)).unwrap().0
    }

    /// Where the caret or the selection stands in each case
    #[derive(Clone, Copy, Debug)]
    enum At {
        Word(&'static str),
        Caret(&'static str),
        Everything,
        Cell,
    }

    fn reset(w: &mut Writer, base: &Document, at: At) {
        // What an earlier press left open (the Symbol window, a panel) is closed
        w.sym = None;
        w.hf_edit = None;
        w.dlg = None;
        w.msg_box = None;
        w.find_open = false;
        w.fl_job = None;
        w.target = Target::Body;
        w.open_list = None;
        w.font_filter = None;
        w.set_doc(base.clone());
        // A docx: direct formatting is allowed (a native document refuses it)
        w.native = false;
        w.undo_stack.clear();
        w.redo_stack.clear();
        w.acted = false;
        w.typing_run = false;
        w.dirty = false;
        let text = w.ed.text().to_string();
        match at {
            At::Word(s) => {
                let i = text.find(s).expect("word");
                w.ed.move_to(i, false);
                w.ed.move_to(i + s.len(), true);
            }
            At::Caret(s) => {
                let i = text.find(s).expect("word") + 1;
                w.ed.move_to(i, false);
            }
            At::Everything => w.ed.select_all(),
            At::Cell => {
                w.switch_target(Target::Cell { table: 0, row: 0, col: 1 });
                w.ed.select_all();
            }
        }
    }

    /// What is wrong with the step the action took, if anything
    fn check(w: &mut Writer, before: &str, depth: usize) -> Option<String> {
        // A box that waits for the text of a new footnote: the mark and the empty note are
        // one step; the box is closed (as Enter does) before the step is taken back
        w.fl_job = None;
        let after = saved(w);
        if after == before {
            return None;
        }
        // Known exception: what is typed or inserted in the header or footer panel (the Page
        // number and Number of pages buttons put their mark there) has the undo of the panel's
        // own text. It is not a step of the document's undo, also not after the panel is closed
        // (listed in the report of 2026-12-22 as not done)
        if w.hf_edit.is_some() {
            return None;
        }
        let steps = w.undo_stack.len() - depth.min(w.undo_stack.len());
        if steps != 1 {
            return Some(format!("{steps} undo steps were taken"));
        }
        w.undo_step();
        let back = saved(w);
        if back != before {
            let i = before.bytes().zip(back.bytes()).position(|(a, b)| a != b).unwrap_or(before.len().min(back.len()));
            let cut = |s: &str| s.get(i.saturating_sub(60)..(i + 60).min(s.len())).unwrap_or("?").to_string();
            return Some(format!("one undo does not give the document as it was: before {:?} after {:?}", cut(before), cut(&back)));
        }
        w.redo_step();
        if saved(w) != after {
            return Some("redo does not bring the change back".into());
        }
        None
    }

    #[gpui::test]
    fn one_undo_takes_back_any_command_and_any_list_pick(cx: &mut gpui::TestAppContext) {
        let _g = crate::macro_tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let base = base();
        let cases = [
            At::Word("plain"),
            At::Caret("plain"),
            At::Everything,
            At::Caret("one"),
            At::Caret("A heading"),
            At::Cell,
        ];
        let mut faults: Vec<String> = Vec::new();
        // The font name and size boxes are not ribbon commands of their own, but they open lists
        let mut ids: Vec<&'static str> = vec!["fontname", "fontsize"];
        for tab in ui::ribbon::WRITER {
            for cmd in tab.cmds {
                if cmd.ready && !SKIP.contains(&cmd.id) && !ids.contains(&cmd.id) {
                    ids.push(cmd.id);
                }
            }
        }
        for id in ids {
            {
                // A new writer for each button: what one button leaves open (a panel, a
                // window) does not hold back the next
                let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
                for at in cases {
                    // The command itself
                    let mut lists: Vec<(&'static str, Vec<String>)> = Vec::new();
                    w.update(cx, |this, cx| {
                        reset(this, &base, at);
                        let before = saved(this);
                        this.run_cmd(id, cx);
                        if let Some(kind) = this.open_list {
                            lists.push((kind, this.list_items(kind).into_iter().map(|(k, _)| k).collect()));
                            this.open_list = None;
                            this.font_filter = None;
                        } else if let Some(why) = check(this, &before, 0) {
                            faults.push(format!("{id} ({at:?}): {why}"));
                        }
                    });
                    // Every pick of the list the button opens
                    for (kind, mut keys) in lists {
                        // Every installed font would take long: the first few are enough
                        keys.truncate(if kind == "fontname" { 6 } else { usize::MAX });
                        for key in keys {
                            w.update(cx, |this, cx| {
                                reset(this, &base, at);
                                let before = saved(this);
                                this.run_cmd(id, cx);
                                if this.open_list != Some(kind) {
                                    return;
                                }
                                this.choose_list(kind, &key, cx);
                                // A pick may open a window of its own (more colours, settings)
                                this.dlg = None;
                                this.msg_box = None;
                                if let Some(why) = check(this, &before, 0) {
                                    faults.push(format!("{id}/{kind}:{key} ({at:?}): {why}"));
                                }
                            });
                        }
                    }
                }
            }
        }
        faults.sort();
        faults.dedup();
        assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
    }

    /// Cut is one step, in the body and in a cell, and the selection comes back with the undo
    #[gpui::test]
    fn cut_undo_typing_runs_and_the_selection(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let base = base();
        w.update(cx, |this, cx| {
            reset(this, &base, At::Word("plain"));
            let before = saved(this);
            let sel = this.ed.selection();
            this.cut_now(cx);
            assert_ne!(saved(this), before, "the cut changed nothing");
            this.undo_step();
            assert_eq!(saved(this), before);
            assert_eq!(this.ed.selection(), sel, "the selection did not come back");
        });
    }

    fn type_in(this: &mut Writer, s: &str) {
        this.before_edit(true);
        this.ed.insert(s);
        this.on_edited();
    }

    /// Typing, undo and typing again: the second typing is a step of its own; and moving the
    /// caret ends a run of typing
    #[gpui::test]
    fn typing_after_an_undo_and_typing_at_two_places_are_separate_steps(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let base = base();
        w.update(cx, |this, _| {
            reset(this, &base, At::Caret("plain"));
            let s0 = saved(this);
            type_in(this, "X");
            type_in(this, "Y");
            let s1 = saved(this);
            this.undo_step();
            assert_eq!(saved(this), s0, "one undo takes back the whole run");
            type_in(this, "Z");
            let s2 = saved(this);
            assert_ne!(s2, s0);
            this.undo_step();
            assert_eq!(saved(this), s0, "the typing after an undo is undone too");
            this.redo_step();
            assert_eq!(saved(this), s2);
            assert_ne!(s1, s2);
            // Two places: the caret moves between the two typings
            this.undo_step();
            let at = this.ed.cursor();
            type_in(this, "A");
            let a = saved(this);
            this.ed.move_to(at + 10, false);
            type_in(this, "B");
            this.undo_step();
            assert_eq!(saved(this), a, "the second place is a step of its own");
            this.undo_step();
            assert_eq!(saved(this), s0);
            // A change from the right panel, then typing: two steps
            this.rp_toggle("p-same");
            let s3 = saved(this);
            assert_ne!(s3, s0);
            type_in(this, "Q");
            this.undo_step();
            assert_eq!(saved(this), s3, "the typing after a panel change is a step of its own");
            this.undo_step();
            assert_eq!(saved(this), s0);
        });
    }

    /// The font size box reads what Euro-Office reads: 1 to 300, steps of 0.5, nothing else
    #[test]
    fn the_size_box_reads_values_as_euro_office_does() {
        use crate::panels::parse_font_size as p;
        assert_eq!(p("13"), Some(13.0));
        assert_eq!(p("+13"), Some(13.0));
        assert_eq!(p("10,5"), Some(10.5));
        assert_eq!(p("10.09"), Some(10.0));
        assert_eq!(p("10.24"), Some(10.5));
        assert_eq!(p("10.74"), Some(11.0));
        assert_eq!(p("0"), Some(1.0));
        assert_eq!(p("0.2"), Some(1.0));
        assert_eq!(p("999"), Some(300.0));
        assert_eq!(p("12."), Some(12.0));
        assert_eq!(p(".5"), Some(1.0));
        assert_eq!(p("abc"), None);
        assert_eq!(p("1 2"), None);
        assert_eq!(p("1.2.3"), None);
        assert_eq!(p("-5"), None);
        assert_eq!(p(""), None);
        assert_eq!(p("."), None);
    }

    /// A document opens with the caret at its top
    #[gpui::test]
    fn a_document_opens_with_the_caret_at_the_top(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let base = base();
        w.update(cx, |this, _| {
            this.set_doc(base.clone());
            assert_eq!(this.ed.cursor(), 0);
            assert!(!this.ed.has_selection());
        });
    }

    /// Typing in the size box goes into the box, not into the document; Enter applies it to the
    /// selection as it was and the step is undone by one undo
    #[gpui::test]
    fn the_size_box_takes_the_typing_and_enter_applies_it(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let base = base();
        w.update(cx, |this, cx| {
            reset(this, &base, At::Word("plain"));
            let (text, sel, before) = (this.ed.text().to_string(), this.ed.selection(), saved(this));
            this.run_cmd("fontsize", cx);
            assert!(this.font_filter.is_some(), "the box is a text field");
            ui::handler::replace(this, None, "1");
            ui::handler::replace(this, None, "3");
            assert_eq!(this.font_filter.as_ref().map(|e| e.text().to_string()).as_deref(), Some("13"));
            assert_eq!(this.ed.text(), text, "the digits did not go into the document");
            // Ctrl+A in the box selects the box's text only
            this.select_all_here();
            assert_eq!(this.ed.selection(), sel);
            assert!(this.decide_list(cx));
            assert!(this.open_list.is_none() && this.font_filter.is_none());
            assert_eq!(this.ed.text(), text);
            let after = saved(this);
            assert!(after.contains("w:val=\"26\""), "13 pt is written as 26 half points");
            this.undo_step();
            assert_eq!(saved(this), before);
            assert_eq!(this.ed.selection(), sel);
            // A wrong value leaves the document alone and the box open
            this.run_cmd("fontsize", cx);
            ui::handler::replace(this, None, "abc");
            assert!(this.decide_list(cx));
            assert_eq!(saved(this), before);
            assert_eq!(this.open_list, Some("fontsize"));
        });
    }

    /// A font name that is typed in the box: the list shows the installed fonts that contain it
    /// (also those that have no kana), and Enter applies the first, in one step of undo
    #[gpui::test]
    fn a_typed_font_name_filters_and_enter_applies_it(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        let base = base();
        w.update(cx, |this, cx| {
            reset(this, &base, At::Word("plain"));
            let before = saved(this);
            let first = this.list_items("fontname").into_iter().next().expect("a font").0;
            this.run_cmd("fontname", cx);
            let want = first.to_lowercase();
            for c in want.chars() {
                ui::handler::replace(this, None, &c.to_string());
            }
            assert!(this.list_items("fontname").iter().any(|(k, _)| *k == first));
            assert!(this.decide_list(cx));
            assert!(this.open_list.is_none());
            assert_ne!(saved(this), before, "the font was not applied");
            this.undo_step();
            assert_eq!(saved(this), before);
        });
    }
}

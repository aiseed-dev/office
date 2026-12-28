//! **紙面の回帰検査。** 同じ入力から同じ絵が出るかを見ます。
//!
//! 2026-08-29 の依頼(DESIGN「チャートと vello の受け持ち」)の
//! 使い道の1つです。
//!
//! # なぜ絵で見るのか
//!
//! 組版の直しは、**数の試験が全部緑のまま見た目だけ壊れる**ことがあります。
//! 実際にこの1週間で3度ありました。
//!
//! * セルの塗りが紙に出ていなかった(模型には在ったのに組む所が見ていない)
//! * 太字が本文から消えていた(run をまとめる条件が大きさしか見ていない)
//! * 紙の色を敷いておらず、字が透明の上に乗って見えなかった
//!
//! どれも「開いて見る」まで分かりませんでした。ここは**開いて見る係を
//! 機械にやらせる**物です。
//!
//! # 控えの持ち方
//!
//! 絵そのものは置きません(バイト数が大きく、書体の版で変わります)。
//! **指紋**([`paper::raster::E::digest`])を `paper/tests/regression.txt` に控え、
//! 次から突き合わせます。
//!
//! 紙面1枚につき指紋を2つ取ります。
//!
//! * `罫線` — 書体を渡さずに描いた絵です。線・塗り・紙の色だけが写ります
//! * `字` — 書体を渡して描いた絵です
//!
//! 分けたのは、CI の機械と手元とで入っている書体が違うからです。1つに
//! まとめると、CI では毎回違う指紋が出て、この検査を切るしかなくなります。
//!
//! `字` は、控えを取ったときと**同じ書体のときだけ**突き合わせます。
//! `罫線` は紙面によります。
//!
//! * 表計算は、列の幅も行の高さもシートが持っているので、書体が変わっても
//!   線と塗りの位置は動きません。**いつも突き合わせます**
//! * 文書は、行の折り返しが字幅で決まります。書体が変わると表の高さも
//!   改ページの位置も動くので、`字` と同じに扱います
//!
//! はじめの3件のうち2件(塗りと紙の色)は、表計算の罫線の側で捕まります。
//!
//! 違いが出たら、この試験は**絵を書き出して**から落ちます。
//! `target/regression/` に出るので、目で見比べてください。
//!
//! # 絵を目で見たいとき
//!
//! ```text
//! REGRESSION=view cargo test -p paper --features raster --test regression -- --nocapture
//! ```
//!
//! 突き合わせずに `target/regression/` へ書き出します。
//!
//! # 控えを取り直すとき
//!
//! 見た目を**わざと**変えたときは、控えを取り直します。
//!
//! ```text
//! REGRESSION=retake cargo test -p paper --features raster --test regression
//! ```
//!
//! **落ちたからといって、まず取り直さないでください。** 取り直すのは、
//! 出た絵を見て「こちらが正しい」と決めた後です。

#![cfg(feature = "raster")]

use std::collections::BTreeMap;
use std::path::PathBuf;

/// 控えの置き場
fn kept_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/regression.txt")
}

/// 出た絵の置き場(落ちたときだけ書きます)
fn out_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/regression")
}

fn kept() -> BTreeMap<String, String> {
    std::fs::read_to_string(kept_path())
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once(char::is_whitespace))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

/// 見本の紙面を作る。**実物の道を通します** — 紙にするのと同じ組み方です
/// 返す組は(名前, 紙面, **書体で形が変わるか**)です。3つ目が真なら、
/// 控えと違う書体のときは罫線も突き合わせません
fn samples() -> Vec<(&'static str, paper::pdfw::Leaf, bool)> {
    // The language decides the column widths of a book whose default font
    // has no name (`book::unnamed_digit_em`); name it, so every machine
    // draws the same pictures
    typeset::font::set_default_language("ja");
    let mut out = Vec::new();

    // ① 表計算。罫線・帯・縞・行番号・ヘッダーとフッター
    let mut sh = book::Sheet::new("売上");
    sh.print_gridlines = true;
    sh.print_headings = true;
    sh.header = Some("&C四月の売上".into());
    sh.footer = Some("&C&P / &N".into());
    for (c, t) in ["支店", "4月", "5月", "合計"].iter().enumerate() {
        let mut cell = book::Cell {
            value: book::Value::Text((*t).into()),
            ..Default::default()
        };
        cell.fmt.bold = true;
        cell.fmt.fill = Some("DDE7F0".into());
        cell.fmt.borders.bottom.on = true;
        sh.set(book::Pos::new(0, c as u32), cell);
    }
    for (r, m) in ["東京", "大阪", "名古屋"].iter().enumerate() {
        let r = r as u32 + 1;
        sh.set(
            book::Pos::new(r, 0),
            book::Cell { value: book::Value::Text((*m).into()), ..Default::default() },
        );
        for c in 1..3u32 {
            let mut cell = book::Cell {
                value: book::Value::Number((r * 300 + c * 120) as f64),
                ..Default::default()
            };
            cell.fmt.number_format = Some("#,##0".into());
            if r.is_multiple_of(2) {
                cell.fmt.fill = Some("F5F7FA".into());
            }
            sh.set(book::Pos::new(r, c), cell);
        }
        let mut sum = book::Cell::input(&format!("=SUM(B{0}:C{0})", r + 1));
        sum.fmt.number_format = Some("#,##0".into());
        sh.set(book::Pos::new(r, 3), sum);
    }
    let mut bk = book::Book::new();
    bk.sheets.clear();
    bk.sheets.push(sh);
    book::calc::recalc_all(&mut bk);
    let setup = paper::grid::PrintSetup::default();
    if let Ok(leaf) = paper::grid::sheet_leaf(&bk.sheets[0], paper::Paper::default(), &setup) {
        // 列の幅も行の高さもシートが持つので、書体では動きません
        out.push(("表計算", leaf, false));
    }

    // ② 文書。見出し・本文・表・註記の帯
    let adoc = "\
= 四月の売上報告

== 明細

|===
|品名 |数量 |金額

|ボールペン |12 |1,800
|ノート |24 |2,880
|===

NOTE: 単価は税抜きです。

本文は *太字* と普通の字が混ざります。日本語の行組みは JIS X 4051 の
禁則で折ります。行頭に「。」や「、」が来ないよう追い出します。
";
    if let Ok(doc) = typeset::adoc::parse(adoc) {
        if let Ok((sheet, page, _bytes)) = paper::doc_to_sheet(&doc, None) {
            if let Some(leaf) = paper::doc_leaf(&sheet, page, 0) {
                // 行の折り返しが字幅で決まるので、書体で形が動きます
                out.push(("文書", leaf, true));
            }
        }
    }

    // ③ 図形。四角・角丸・楕円・矢印・線・折れ線と、図形の中の文字。
    //    **チャートもこの道を通ります**(図形の集まりとして描くので)
    let mut zu = book::Sheet::new("図形");
    for (i, (kind, fill, line)) in [
        ("rect", Some("DDE7F0"), Some("2E5A87")),
        ("roundRect", Some("F5E6D3"), None),
        ("ellipse", None, Some("C0504D")),
        ("rightArrow", Some("9BBB59"), None),
        ("diamond", Some("8064A2"), Some("403152")),
        ("line", None, Some("333333")),
    ]
    .iter()
    .enumerate()
    {
        zu.shapes_new.push(book::SheetShape {
            at: book::Pos::new(1, 1),
            dx_px: 20.0 + (i % 3) as f32 * 130.0,
            dy_px: 20.0 + (i / 3) as f32 * 90.0,
            width_px: 110.0,
            height_px: 70.0,
            kind: (*kind).into(),
            fill: fill.map(|s| s.to_string()),
            line: line.map(|s| s.to_string()),
            line_w: 1.5,
            alpha: 1.0,
            ..Default::default()
        });
    }
    // 回転と反転、そして図形の中の文字
    zu.shapes_new.push(book::SheetShape {
        at: book::Pos::new(1, 1),
        dx_px: 20.0,
        dy_px: 200.0,
        width_px: 150.0,
        height_px: 80.0,
        kind: "rect".into(),
        fill: Some("FFF2CC".into()),
        line: Some("BF8F00".into()),
        text: Some("回した箱".into()),
        rot: 20.0,
        line_w: 1.5,
        alpha: 1.0,
        ..Default::default()
    });
    // 影と半透明。**紙は長くどちらも無視していました**(2026-08-29)
    zu.shapes_new.push(book::SheetShape {
        at: book::Pos::new(1, 1),
        dx_px: 220.0,
        dy_px: 300.0,
        width_px: 110.0,
        height_px: 70.0,
        kind: "roundRect".into(),
        fill: Some("4472C4".into()),
        line: Some("2E5A87".into()),
        line_w: 1.5,
        alpha: 1.0,
        shadow: true,
        ..Default::default()
    });
    zu.shapes_new.push(book::SheetShape {
        at: book::Pos::new(1, 1),
        dx_px: 290.0,
        dy_px: 330.0,
        width_px: 110.0,
        height_px: 70.0,
        kind: "ellipse".into(),
        fill: Some("C0504D".into()),
        line: Some("8C3A38".into()),
        line_w: 1.5,
        alpha: 0.5,
        ..Default::default()
    });
    // 折れ線(スパークライン)。points を使う道
    zu.shapes_new.push(book::SheetShape {
        at: book::Pos::new(1, 1),
        dx_px: 220.0,
        dy_px: 200.0,
        width_px: 160.0,
        height_px: 70.0,
        kind: "spark".into(),
        line: Some("4472C4".into()),
        line_w: 2.0,
        alpha: 1.0,
        points: (0..8)
            .map(|i| book::PathPoint {
                at: (i as f32 / 7.0, [0.2, 0.6, 0.35, 0.9, 0.5, 0.75, 0.3, 0.65][i]),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    });
    if let Ok(leaf) =
        paper::grid::sheet_leaf(&zu, paper::Paper::default(), &paper::grid::PrintSetup::default())
    {
        // 図形の場所も形も紙の座標で決まるので、書体では動きません
        // (中の文字だけは動くので、そこは「字」の側が見ます)
        out.push(("図形", leaf, false));
    }

    // ④ 絵と透かし。**この2つは長く描かれていませんでした**(2026-08-29)。
    //    紙には出るのに絵には出ず、黙って消えていました
    out.push((
        "絵と透かし",
        paper::pdfw::Leaf {
            size_mm: Some((210.0, 297.0)),
            watermark: Some("見本".into()),
            images: vec![paper::pdfw::Image {
            within: None,
                x_mm: 30.0,
                y_mm: 200.0,
                w_mm: 60.0,
                h_mm: 40.0,
                data: std::sync::Arc::new(band_png()),
                z: 0,
                clip: None,
                turn: Default::default(),
            }],
            rules: vec![paper::pdfw::Rule {
                x1_mm: 30.0,
                y1_mm: 195.0,
                x2_mm: 180.0,
                y2_mm: 195.0,
                w_mm: 0.3,
                rgb: (0.2, 0.2, 0.2),
                ..Default::default()
            }],
            ..Default::default()
        },
        // 絵の場所も罫線も紙の座標で決まるので、書体では動きません
        false,
    ));
    out
}

/// 見本の絵。赤緑青の帯を PNG にします(**同じ入力から同じバイト列**)
fn band_png() -> Vec<u8> {
    let (w, h) = (60u32, 40u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for _ in 0..w {
            let c: [u8; 4] = if y < h / 3 {
                [220, 60, 60, 255]
            } else if y < h * 2 / 3 {
                [60, 170, 90, 255]
            } else {
                [60, 90, 200, 255]
            };
            rgba.extend_from_slice(&c);
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().expect("PNG の頭");
    wr.write_image_data(&rgba).expect("PNG の中身");
    wr.finish().expect("PNG の締め");
    out
}

/// 書体の見分け。**同じ書体か**を言えればよいので、名前とバイト列の指紋です
fn face_mark_of(fam: &str, data: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{}/{h:016x}", fam.replace(char::is_whitespace, "_"))
}

/// **同じ入力から同じ絵が出る。**
#[test]
fn the_same_paper_draws_the_same_picture() {
    let mode = std::env::var("REGRESSION").unwrap_or_default();
    let retake = mode == "retake";
    // **目で見たいとき。** 突き合わせずに絵だけ書き出します
    let view_only = mode == "view";
    let (fam, _) = typeset::font::for_document(None).expect("日本語の書体が要る");
    let data = typeset::font::load(fam).expect("書体が読めない");
    let mark = face_mark_of(&fam.name, &data);

    let before = kept();
    // 控えを取ったときと同じ書体か。違えば**字の指紋は見送ります**
    let same_face = before.get("書体").is_some_and(|m| *m == mark);
    if !same_face && !retake {
        eprintln!(
            "控えは別の書体で取られています。\n\
             書体で形が動かない紙面の罫線だけ突き合わせます\n\
             \u{3000}控え {}\n\u{3000}いま {mark}",
            before.get("書体").map(String::as_str).unwrap_or("(なし)")
        );
    }

    let mut now: BTreeMap<String, String> = BTreeMap::new();
    now.insert("書体".into(), mark);
    let mut different: Vec<String> = Vec::new();
    let mut seen = 0usize;

    for (the_name, leaf, may_move) in samples() {
        let (w, h) = leaf.size_mm.unwrap_or((210.0, 297.0));
        for (kind_name, e) in [
            ("罫線", paper::raster::render_leaf(&leaf, w, h, 3.0)),
            ("字", paper::raster::render_with(&leaf, w, h, 3.0, Some(&data))),
        ] {
            let key = format!("{the_name}/{kind_name}");
            let digest = e.digest();
            now.insert(key.clone(), digest.clone());
            if view_only {
                let dir = out_dir();
                let _ = std::fs::create_dir_all(&dir);
                if let Ok(png) = e.png() {
                    let add_path = dir.join(format!("{the_name}_{kind_name}.png"));
                    let _ = std::fs::write(&add_path, png);
                    eprintln!("{} {}×{} 指紋 {digest}", add_path.display(), e.w, e.h);
                }
                continue;
            }
            if (kind_name == "字" || may_move) && !same_face {
                continue;
            }
            seen += 1;
            match before.get(&key) {
                Some(m) if *m == digest => {}
                Some(m) => {
                    // **落ちる前に絵を出します。** 目で見比べられないと直せません
                    let dir = out_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    if let Ok(png) = e.png() {
                        let _ = std::fs::write(dir.join(format!("{the_name}_{kind_name}.png")), png);
                    }
                    different.push(format!("  {key}: 控え {m} → いま {digest}"));
                }
                None => different.push(format!("  {key}: 控えがありません(いま {digest})")),
            }
        }
    }
    assert!(now.len() > 1, "見本の紙面が1枚も組めていない");
    assert!(retake || view_only || seen > 0, "突き合わせた指紋が1つも無い");
    if view_only {
        return;
    }

    if retake {
        let mut s = String::from(
            "# 紙面の指紋(paper/tests/regression.rs が使います)\n\
             #\n\
             # **手で書き替えないでください。** 取り直すときは:\n\
             #   REGRESSION=retake cargo test -p paper --features raster --test regression\n\
             #\n\
             # 書体の版が変わると字の形が変わり、指紋も変わります。\n\
             # そのときは出た絵を見て、正しいことを確かめてから取り直します。\n\
             #\n\
             # 「罫線」は書体を渡さずに描いた絵、「字」は渡して描いた絵です。\n\
             # 「書体」の行と今の書体が違うとき、「字」の行は見送られます。\n",
        );
        for (k, v) in &now {
            s.push_str(&format!("{k} {v}\n"));
        }
        std::fs::write(kept_path(), s).expect("控えが書けない");
        return;
    }

    assert!(
        different.is_empty(),
        "紙面の絵が控えと違います:\n{}\n\n\
         出た絵は target/regression/ にあります。**目で見比べてください。**\n\
         こちらが正しいと決めたら、控えを取り直します:\n\
         \u{3000}REGRESSION=retake cargo test -p paper --features raster --test regression",
        different.join("\n")
    );
}

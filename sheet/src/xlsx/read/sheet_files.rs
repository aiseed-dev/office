//! The parts that belong to one sheet: comments, tables and the drawing

use super::*;

/// The comments of a sheet: the notes, the threads (which stand above the notes) and the boxes
pub(super) fn comments<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    rels: &[Rel],
    persons: &std::collections::BTreeMap<String, String>,
    sh: &mut Sheet,
) {
    let mut comment_raw: Vec<(Pos, String)> = Vec::new();
    // コメント(commentsN.xml)。rels の type で結ばれている
    if let Some((_, _, target, _)) =
        rels.iter().find(|(_, ty, _, _)| ty.ends_with("/comments"))
    {
        if let Ok(mut f) = zip.by_name(&resolve_target(target)) {
            let mut cs = String::new();
            let _ = f.read_to_string(&mut cs);
            for (p, t) in parse_comments(&cs) {
                sh.comments.insert(p, t);
            }
            comment_raw = parse_comment_texts(&cs);
        }
    }
    // **スレッドのコメントが本体。** 古い commentsN.xml はその写しなので、
    // 両方あるときはこちらで上書きする — 写しだけ読んでいると返信が
    // 見えず、直した内容も Excel 側へ届かない(2026-08-13 に実測)
    for (_, _, target, _) in
        rels.iter().filter(|(_, t, _, _)| t.ends_with("/threadedComment"))
    {
        if let Ok(mut f) = zip.by_name(&resolve_target(target)) {
            let mut ts = String::new();
            let _ = f.read_to_string(&mut ts);
            for (p, t) in parse_threaded_comments(&ts, persons) {
                sh.comments.insert(p, t);
            }
        }
    }
    // The rich text and the box of each comment, kept while the comment is not edited
    for (p, text) in comment_raw {
        if let Some(th) = sh.comments.get(&p) {
            sh.comment_keep.insert(p, (text, th.flatten()));
        }
    }
    if let Some((_, _, target, _)) = rels.iter().find(|(_, ty, _, _)| ty.ends_with("/vmlDrawing")) {
        if let Ok(mut f) = zip.by_name(&resolve_target(target)) {
            let mut vs = String::new();
            let _ = f.read_to_string(&mut vs);
            for (p, shape) in parse_comment_shapes(&vs) {
                sh.comment_vml.insert(p, shape);
            }
        }
    }
}

/// The table parts of a sheet
pub(super) fn tables<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    rels: &[Rel],
    dxfs: &[book::CondLook],
    styles: &[std::sync::Arc<book::table_style::OwnStyle>],
    sh: &mut Sheet,
    rep: &mut Report,
) {
    for (_, _ty, target, _) in rels.iter().filter(|(_, t, _, _)| t.ends_with("/table")) {
        let tpath = resolve_target(target);
        let mut tx = String::new();
        if let Ok(mut f) = zip.by_name(&tpath) {
            let _ = f.read_to_string(&mut tx);
        }
        if let Some(mut t) = parse_table(&tx) {
            t.own_style = styles.iter().find(|s| t.style.as_ref() == Some(&s.name)).cloned();
            if tx.contains("<autoFilter") {
                let f = parse_auto_filter(&tx, dxfs, &|c| visible_filter_values(sh, c, None), rep);
                if let Some(f) = f {
                    take_filter_rows(sh, &f);
                    sh.table_filters.insert(t.name.clone(), f);
                }
            }
            let keep = parse_table_keep(&tx);
            if keep != book::TableKeep::default() {
                sh.table_keep.insert(t.name.clone(), keep);
            }
            sh.tables.push(t);
        } else {
            rep.note("表オブジェクト(範囲が読めない)");
        }
    }
}

/// The drawing of a sheet: pictures, shapes and diagrams go to the sheet; the charts are returned
pub(super) fn drawing<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    rels: &[Rel],
    theme_colors: &[String],
    sheet: usize,
    sh: &mut Sheet,
    rep: &mut Report,
) -> Vec<PendingChart> {
    let mut charts: Vec<PendingChart> = Vec::new();
    // 画像(drawing)。**表示のために**読む — 保存は原文の持ち越しが担うので、
    // ここで読んだ絵を書き直すことはしない(図形など理解しない部品を壊さない)
    if let Some((_, _, target, _)) =
        rels.iter().find(|(_, ty, _, _)| ty.ends_with("/drawing"))
    {
        let dpath = resolve_target(target);
        let mut dx = String::new();
        if let Ok(mut f) = zip.by_name(&dpath) {
            let _ = f.read_to_string(&mut dx);
        }
        let drels = {
            let (dir, base) = dpath.rsplit_once('/').unwrap_or(("xl/drawings", &dpath));
            format!("{dir}/_rels/{base}.rels")
        };
        let mut rx = String::new();
        if let Ok(mut f) = zip.by_name(&drels) {
            let _ = f.read_to_string(&mut rx);
        }
        let dmap = parse_rels(&rx);
        // The anchors come in file order, which is the stacking order:
        // the first at the bottom (ECMA-376 Part 1 §20.5.2.35, §19.3.1.45)
        // The anchors an earlier save of this program wrote carry its mark: the pictures
        // and shapes in them are this program's own objects again (`images_new`,
        // `shapes_new`), which the next save writes from the model and takes out of the
        // carried drawing; the others are the received drawing of another program
        let (anchor_list, anchor_spans) = parse_drawing_anchors_spans(&dx, theme_colors);
        // The shapes of a group share one anchor: they move with their cells and are not
        // sized one by one
        for (z, sp) in anchor_spans.iter().enumerate() {
            if anchor_spans.iter().filter(|o| *o == sp).count() > 1 {
                sh.anchor_kind.insert(z as u32, book::AnchorKind::One);
            }
        }
        for (z, (at, ox_emu, oy_emu, cx_emu, cy_emu, kind)) in anchor_list.into_iter().enumerate() {
            let own = anchor_spans
                .get(z)
                .and_then(|&(a, b)| dx.get(a..b))
                .is_some_and(|t| t.contains(super::super::write::OWN_MARK));
            let z = z as u32;
            if !own && !sh.anchor_kind.contains_key(&z) {
                if let Some(t) = anchor_spans.get(z as usize).and_then(|&(a, b)| dx.get(a..b)) {
                    let lies = kind.lies();
                    sh.anchor_kind.insert(z, if lies { book::AnchorKind::One } else { anchor_kind_of(t) });
                }
            }
            let (width_px, height_px) =
                (cx_emu as f32 / 9525.0, cy_emu as f32 / 9525.0);
            match kind {
                DrawKind::Image(embed, look) => {
                    let Some((_, _, t, _)) =
                        dmap.iter().find(|(id, _, _, _)| *id == embed)
                    else {
                        rep.note("画像(実体への参照が無い)");
                        continue;
                    };
                    let mpath = resolve_target(t);
                    let mut data = Vec::new();
                    if let Ok(mut f) = zip.by_name(&mpath) {
                        let _ = f.read_to_end(&mut data);
                    }
                    if data.is_empty() {
                        rep.note("画像(実体が見つからない)");
                        continue;
                    }
                    // The offset inside the from cell (xdr:from colOff and
                    // rowOff), as for shapes; a photo placed in the middle
                    // of its box came back at the box's corner
                    let pic = book::SheetImage {
                        file: String::new(),
                        look,
                        at,
                        dx_px: ox_emu as f32 / 9525.0,
                        dy_px: oy_emu as f32 / 9525.0,
                        width_px,
                        height_px,
                        data,
                        z: if own { 0 } else { z },
                    };
                    if own {
                        sh.images_new.push(pic);
                    } else {
                        sh.images.push(pic);
                    }
                }
                DrawKind::Shape(mut sp) => {
                    // **描けない形を黙って四角にしない。** 保存では
                    // prstGeom の名前をそのまま返すので原本は壊れないが、
                    // 画面では四角に見える — 見える物が違うなら言う
                    if !book::can_draw(&sp.kind) {
                        rep.note("表示できない図形(代わりに四角を表示)");
                    }
                    sp.at = at;
                    sp.width_px = width_px;
                    sp.height_px = height_px;
                    // ずらし(colOff/rowOff)も読む — SmartArt の
                    // 図形の集まりが保存後も同じ場所に見える
                    sp.dx_px = ox_emu as f32 / 9525.0;
                    sp.dy_px = oy_emu as f32 / 9525.0;
                    if own {
                        sp.z = 0;
                        sh.shapes_new.push(*sp);
                    } else {
                        sp.z = z;
                        sh.shapes.push(*sp);
                    }
                }
                // **SmartArt.** The laid-out result (the diagram drawing part) is
                // read as shapes inside the frame. They are display copies: the
                // original drawing keeps the graphicFrame and the diagram parts,
                // and a save with the original writes only that (the read
                // shapes are not written then, as for every shape read).
                // MS-ODRAWXML 2.1.3 (the diagram drawing part); schema in 5.6
                DrawKind::SmartArt(dm) => {
                    let drawing = dmap
                        .iter()
                        .find(|(id, _, _, _)| *id == dm)
                        .and_then(|(_, _, t, _)| {
                            let mut data = String::new();
                            zip.by_name(&resolve_target(t)).ok()?.read_to_string(&mut data).ok()?;
                            diagram_drawing_rel_id(&data)
                        })
                        .and_then(|rid| {
                            let (_, _, t, _) = dmap.iter().find(|(id, _, _, _)| *id == rid)?;
                            let mut d = String::new();
                            zip.by_name(&resolve_target(t)).ok()?.read_to_string(&mut d).ok()?;
                            Some(d)
                        });
                    let Some(drawing) = drawing else {
                        rep.note("SmartArt(図形の絵が無いので表示できない)");
                        continue;
                    };
                    for (x, y, cx, cy, mut sp) in parse_diagram_drawing(&drawing, theme_colors) {
                        if !book::can_draw(&sp.kind) {
                            rep.note("表示できない図形(代わりに四角を表示)");
                        }
                        sp.at = at;
                        sp.dx_px = (ox_emu + x) as f32 / 9525.0;
                        sp.dy_px = (oy_emu + y) as f32 / 9525.0;
                        sp.width_px = cx as f32 / 9525.0;
                        sp.height_px = cy as f32 / 9525.0;
                        sp.z = z;
                        sh.shapes.push(sp);
                    }
                }
                // **持たないが、黙らない。** グラフの模型は持たない
                // 決めなので描かないが、在ったことは帳簿に載せる。
                // 原本の drawing は保存で持ち越されるので壊れはしない
                DrawKind::Chart(rid, to) => {
                    // **A display copy.** Line and area charts are drawn as shapes after
                    // the columns and rows are measured (`read_with`); the original
                    // drawing and chart parts are carried over by a save, so the chart
                    // in the saved file is the original
                    let parsed = dmap
                        .iter()
                        .find(|(id, _, _, _)| *id == rid)
                        .and_then(|(_, _, t, _)| {
                            let mut x = String::new();
                            zip.by_name(&resolve_target(t)).ok()?.read_to_string(&mut x).ok()?;
                            let drawn = super::super::chart_read::read_chart(&x, theme_colors).is_some();
                            Some((x, resolve_target(t), drawn))
                        });
                    // A kind of chart that is not drawn is held too: its ranges and its
                    // place follow the rows and columns
                    if !parsed.as_ref().is_some_and(|p| p.2) {
                        rep.note("グラフ(chart)");
                    }
                    if let Some((xml, part, _)) = parsed {
                        charts.push(PendingChart {
                            xml,
                            part,
                            sheet,
                            at,
                            off: (ox_emu as f32 / 9525.0, oy_emu as f32 / 9525.0),
                            to,
                            size: (width_px, height_px),
                            // Written by this program from the model: a save writes it again
                            z: if own { book::DETACHED_Z } else { z },
                            theme: theme_colors.to_vec(),
                        });
                    }
                }
                // **数式は絵にして置きます。** Excel はテキストボックスの
                // 中に OMML で書きますが、こちらは LaTeX を組めるので、
                // 読んだ式を組んで画像として置きます。大きさは組んだ
                // 結果の寸法です(テキストボックスの大きさではありません)。
                // 保存では原本の drawing が持ち越されるので、Excel へ
                // 返したときも数式のままです
                DrawKind::Math(tex) => {
                    let moji = typeset::font::for_document(None)
                        .ok()
                        .and_then(|(f, _)| typeset::font::load(f).ok());
                    match typeset::math::kumu(&tex, 11.0, moji.as_deref()) {
                        Ok(k) => sh.images.push(book::SheetImage {
                            file: String::new(),
                            look: Default::default(),
                            at,
                            dx_px: ox_emu as f32 / 9525.0,
                            dy_px: oy_emu as f32 / 9525.0,
                            width_px: k.w_mm * 96.0 / 25.4,
                            height_px: k.h_mm * 96.0 / 25.4,
                            data: k.png,
                            z,
                        }),
                        Err(e) => rep.note(&format!("数式(組めません: {e})")),
                    }
                }
            }
        }
    }
    charts
}

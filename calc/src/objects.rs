//! **図形と画像、検索と絞り込み。** 盤面の上に載るもの。

use crate::*;

/// 折れ線の束(1本 = 点の並び)。図形の当たり判定に使います。
type Polylines = Vec<Vec<(f32, f32)>>;

impl Calc {

    /// The box of a shape on the screen (left, top, width, height), scaled by the zoom
    /// as the cells and pictures are. None when its anchor cell is not on the screen
    pub(crate) fn shape_rect(&self, sp: &book::SheetShape) -> Option<(f32, f32, f32, f32)> {
        let (sx, sy) = self.cell_origin_px(sp.at)?;
        let z = self.zoom;
        Some((sx + sp.dx_px * z, sy + sp.dy_px * z, sp.width_px * z, sp.height_px * z))
    }

    /// この格子座標に**このアプリで挿した図形**があるか(上に描かれた順 = 後勝ち)。
    /// 返すのは (番号, 図形の左上px, 右下隅の掴みか)。
    pub(crate) fn shape_at(&self, x: f32, y: f32) -> Option<(usize, (f32, f32), bool)> {
        for (i, sp) in self.sheet().shapes_new.iter().enumerate().rev() {
            let Some((sx, sy, w, h)) = self.shape_rect(sp) else { continue };
            if x >= sx && x <= sx + w && y >= sy && y <= sy + h {
                let corner = x >= sx + w - 12.0 && y >= sy + h - 12.0;
                return Some((i, (sx, sy), corner));
            }
        }
        None
    }

    /// The selected picture `i`: the numbers count the pictures read from the file first and the
    /// ones made in the app after them
    pub(crate) fn img_ref(&self, i: usize) -> Option<&book::SheetImage> {
        let sh = self.sheet();
        match i.checked_sub(sh.images.len()) {
            None => sh.images.get(i),
            Some(k) => sh.images_new.get(k),
        }
    }

    pub(crate) fn img_mut(&mut self, i: usize) -> Option<&mut book::SheetImage> {
        let sh = self.sheet_mut();
        let n = sh.images.len();
        match i.checked_sub(n) {
            None => sh.images.get_mut(i),
            Some(k) => sh.images_new.get_mut(k),
        }
    }

    /// 画像(グラフ)の当たり判定。上に描かれた物が先(このアプリで挿した分、次に読み込んだ分)。
    /// 返す番号は `img_ref` の番号。読み込んだ画像の保存は、原文の drawing の
    /// アンカーだけを書き換える
    pub(crate) fn image_at(&self, x: f32, y: f32) -> Option<(usize, (f32, f32), bool)> {
        let n_read = self.sheet().images.len();
        let all = self.sheet().images.iter().chain(self.sheet().images_new.iter()).enumerate();
        // The ones read keep the file's order, the ones made here come after (as they are drawn)
        let mut order: Vec<(usize, &book::SheetImage)> = all.collect();
        order.sort_by_key(|(k, im)| if *k < n_read { (0u8, im.z, *k) } else { (1, 0, *k) });
        for (i, im) in order.into_iter().rev() {
            let Some((sx, sy)) = self.cell_origin_px(im.at) else { continue };
            // Pictures scale with the zoom as the cells do
            let z = self.zoom;
            let (sx, sy) = (sx + im.dx_px * z, sy + im.dy_px * z);
            let (w, h) = (im.width_px * z, im.height_px * z);
            if x >= sx && x <= sx + w && y >= sy && y <= sy + h {
                let corner = x >= sx + w - 12.0 && y >= sy + h - 12.0;
                return Some((i, (sx, sy), corner));
            }
        }
        None
    }

    /// On a shape that the file had (a picture of the file is selected by `image_at`)
    pub(crate) fn read_image_at(&self, x: f32, y: f32) -> bool {
        // Received shapes (a SmartArt's shapes, text art, any shape the file
        // had) are not selected, so they cannot be moved, resized, edited or
        // deleted: the save writes the original drawing as received, and an
        // edit would be lost. The click says so. (A received picture can be
        // moved and resized since 2026-12-13, but not deleted.)
        self.sheet().shapes.iter().any(|sp| {
            self.shape_rect(sp).is_some_and(|(sx, sy, w, h)| {
                x >= sx && x <= sx + w && y >= sy && y <= sy + h
            })
        })
    }

    /// 画像のドラッグ(移動 or 右下の掴みで大きさ変更)。図形と同じ作法
    pub(crate) fn image_drag_at(&mut self, x: f32, y: f32, shift: bool) {
        let Some((i, (gx, gy), (ox, oy), resize)) = self.img_drag else { return };
        self.moved_step();
        if self.img_ref(i).is_none() {
            return;
        }
        let z = self.zoom.max(0.01);
        if resize {
            // 比を保って大きさを変える(絵が歪まない)
            let Some(im) = self.img_mut(i) else { return };
            let ratio = if im.width_px > 0.0 { im.height_px / im.width_px } else { 1.0 };
            im.width_px = ((x - ox) / z).max(16.0);
            im.height_px = (im.width_px * ratio).max(16.0);
            let (w, h) = (im.width_px, im.height_px);
            self.dirty = true;
            self.status = ui::tf!("size_px", w, h).into();
        } else {
            // Shift で横か縦に縛る(大きさ変更は元から比を保っている)
            let (mut mx, mut my) = (x - gx, y - gy);
            if shift {
                if mx.abs() >= my.abs() {
                    my = 0.0;
                } else {
                    mx = 0.0;
                }
            }
            let (nx, ny) = (ox + mx, oy + my);
            if let (Some(c), Some(r)) = (self.col_at(nx.max(self.head_w())), self.row_at(ny.max(self.head_h()))) {
                let at = Pos::new(r, c);
                if let Some((cx0, cy0)) = self.cell_origin_px(at) {
                    let (dx, dy) = ((nx - cx0).max(0.0) / z, (ny - cy0).max(0.0) / z);
                    let Some(im) = self.img_mut(i) else { return };
                    if im.at != at || (im.dx_px - dx).abs() > 0.5 || (im.dy_px - dy).abs() > 0.5 {
                        im.at = at;
                        im.dx_px = dx;
                        im.dy_px = dy;
                        self.dirty = true;
                        self.status = ui::tf!("picture_anchored", at.a1()).into();
                    }
                }
            }
        }
    }

    /// 選んだ図形たちを **1枚の SVG** にまとめる。
    ///
    /// `SheetShape::to_svg` は1つで完結した `<svg>` を返すので、束ねるには
    /// 外側の包みを外して位置をずらして並べ直す。**画素にはしない** —
    /// うちの図形は素が SVG で、PNG に焼くと嘘の解像度が付く(既存の方針)。
    ///
    /// 画面に無い(位置の測れない)図形は入れられないので、入らなかった分は
    /// 呼ぶ側が数えて言う。黙って欠けた図を書き出さない。
    pub(crate) fn shapes_svg(&self, idx: &[usize]) -> String {
        let inner = |svg: &str| -> String {
            // `<svg …>` の閉じ `>` から `</svg>` まで
            match (svg.find('>'), svg.rfind("</svg>")) {
                (Some(a), Some(b)) if b > a => svg[a + 1..b].to_string(),
                _ => String::new(),
            }
        };
        let mut parts: Vec<(f32, f32, f32, f32, String)> = Vec::new();
        for &k in idx {
            let Some(sp) = self.sheet().shapes_new.get(k) else { continue };
            // Unscaled px (the file's size), so the picture is the same at any zoom
            let Some((x, y)) = self.cell_origin_px(sp.at) else { continue };
            let z = self.zoom.max(0.01);
            let (x, y) = (x / z, y / z);
            parts.push((
                x + sp.dx_px,
                y + sp.dy_px,
                sp.width_px.max(4.0),
                sp.height_px.max(4.0),
                inner(&sp.to_svg()),
            ));
        }
        if parts.len() <= 1 {
            // 1つなら素の姿のまま(余計な包みを足さない)
            return idx
                .first()
                .and_then(|k| self.sheet().shapes_new.get(*k))
                .map(|sp| sp.to_svg())
                .unwrap_or_default();
        }
        let x0 = parts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let y0 = parts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let x1 = parts.iter().map(|p| p.0 + p.2).fold(f32::NEG_INFINITY, f32::max);
        let y1 = parts.iter().map(|p| p.1 + p.3).fold(f32::NEG_INFINITY, f32::max);
        // 影のぶんの余白(to_svg が 4px ずらして描く)を右下に足す
        let (w, h) = ((x1 - x0 + 8.0).max(4.0), (y1 - y0 + 8.0).max(4.0));
        let body: String = parts
            .iter()
            .map(|(x, y, _, _, inner)| {
                format!(r#"<g transform="translate({:.2} {:.2})">{inner}</g>"#, x - x0, y - y0)
            })
            .collect();
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}">{body}</svg>"#
        )
    }

    /// The first move of a drag makes the step for Undo
    pub(crate) fn moved_step(&mut self) {
        if std::mem::take(&mut self.grabbed) {
            self.checkpoint();
        }
    }

    /// Deletes the selected picture (the Delete key)
    pub(crate) fn delete_selected_image(&mut self) -> bool {
        let Some(i) = self.img_sel.take() else { return false };
        let n_read = self.sheet().images.len();
        if i < n_read {
            // A picture of the file goes out of the carried drawing on the next save
            self.checkpoint();
            self.sheet_mut().images.remove(i);
            self.dirty = true;
            self.status = ui::t!("image_deleted_ctrl_z").into();
            return true;
        }
        if self.sheet().images_new.len() <= i - n_read {
            return false;
        }
        self.checkpoint();
        self.sheet_mut().images_new.remove(i - n_read);
        self.dirty = true;
        self.status = ui::t!("image_deleted_ctrl_z").into();
        true
    }

    /// 図形の右クリックメニューの実体(切り貼り・重なり順・回転・SVG保存)。
    /// window を要らなくしてあるので試験からそのまま呼べる
    pub(crate) fn shape_menu_action(&mut self, id: &str) {
        match id {
            // ポイントの編集(入切)。**点で形を作る図形でだけ**
            "sh-points" => {
                if self.point_edit.is_some() {
                    self.point_edit = None;
                    self.pt_drag = None;
                    self.status = ui::t!("left_point_editing").into();
                    return;
                }
                let Some(i) = self.shape_sel else { return };
                if self.sheet().shapes_new.get(i).map(|s| s.points.len()).unwrap_or(0) < 2 {
                    self.status =
                        ui::t!("shape_no_vertices_use").into();
                    return;
                }
                self.point_edit = Some(i);
                self.status =
                    ui::t!("point_editing_drag_point").into();
            }
            "sh-copy" | "sh-cut" => {
                let Some(i) = self.shape_sel else { return };
                let Some(sp) = self.sheet().shapes_new.get(i).cloned() else { return };
                self.shape_clip = Some(sp);
                if id == "sh-cut" {
                    self.checkpoint();
                    self.sheet_mut().shapes_new.remove(i);
                    self.shape_sel = None;
                    self.point_edit = None;
                    self.shape_multi.clear();
                    self.dirty = true;
                    self.status = ui::t!("cut_shape_paste_brings").into();
                } else {
                    self.status = ui::t!("copied_shape").into();
                }
            }
            "sh-paste" => {
                let Some(mut sp) = self.shape_clip.clone() else {
                    self.status = ui::t!("no_shape_paste_copy").into();
                    return;
                };
                self.checkpoint();
                sp.at = self.cursor;
                (sp.dx_px, sp.dy_px) = (4.0, 4.0);
                self.sheet_mut().shapes_new.push(sp);
                self.shape_sel = Some(self.sheet().shapes_new.len() - 1);
                self.dirty = true;
                self.status = ui::tf!("pasted_shape", self.cursor.a1()).into();
            }
            "sh-del" => {
                // Ctrl+クリックの束ごと消す(Del キーと同じ振る舞い)
                let Some(i) = self.shape_sel.take() else { return };
                let mut idx: Vec<usize> = std::mem::take(&mut self.shape_multi);
                idx.push(i);
                // **束ねた図形は束ごと消えます**(2026-08-29)
                let mut bundle: Vec<usize> = Vec::new();
                for &k in &idx {
                    bundle.extend(self.shape_group_idx(k));
                }
                idx.extend(bundle);
                idx.sort_unstable();
                idx.dedup();
                idx.retain(|&k| k < self.sheet().shapes_new.len());
                if idx.is_empty() {
                    return;
                }
                self.checkpoint();
                for k in idx.iter().rev() {
                    self.sheet_mut().shapes_new.remove(*k);
                }
                self.dirty = true;
                self.status = if idx.len() == 1 {
                    ui::t!("shape_deleted_ctrl_z").into()
                } else {
                    ui::tf!("deleted_shapes_ctrl_z", idx.len()).into()
                };
            }
            // 重なり順 = shapes_new の並び(後に描く方が前)。
            // 並びが変わると束の番号が狂うので、束は解いて主の1つに絞る
            "sh-front" | "sh-forward" | "sh-backward" | "sh-back" => {
                self.shape_multi.clear();
                let Some(i) = self.shape_sel else { return };
                let len = self.sheet().shapes_new.len();
                if len <= i {
                    return;
                }
                let j = match id {
                    "sh-front" => len - 1,
                    "sh-forward" => (i + 1).min(len - 1),
                    "sh-backward" => i.saturating_sub(1),
                    _ => 0,
                };
                if i == j {
                    self.status = ui::t!("already_there_shapes_drawn").into();
                    return;
                }
                self.checkpoint();
                let sp = self.sheet_mut().shapes_new.remove(i);
                self.sheet_mut().shapes_new.insert(j, sp);
                self.shape_sel = Some(j);
                self.dirty = true;
                self.status = match id {
                    "sh-front" => ui::t!("moved_front").into(),
                    "sh-forward" => ui::t!("moved_forward").into(),
                    "sh-backward" => ui::t!("moved_backward").into(),
                    _ => ui::t!("moved_back").into(),
                };
            }
            "sh-rot-r" | "sh-rot-l" => {
                let d = if id == "sh-rot-r" { 90.0 } else { -90.0 };
                self.shape_edit(move |sp| sp.rot = (sp.rot + d).rem_euclid(360.0));
                self.status = ui::t!("rotated_90").into();
            }
            "sh-flip-h" => {
                self.shape_edit(|sp| sp.flip_h = !sp.flip_h);
                self.status = ui::t!("flipped_left_right").into();
            }
            "sh-flip-v" => {
                self.shape_edit(|sp| sp.flip_v = !sp.flip_v);
                self.status = ui::t!("flipped_top_bottom").into();
            }
            // 画像として保存 = SVG(うちの図形の素の姿。嘘の PNG 変換はしない)
            "sh-save" => {
                let Some(i) = self.shape_sel else { return };
                if self.sheet().shapes_new.get(i).is_none() {
                    return;
                }
                // **束ねてあれば1枚にまとめる。** SmartArt は「うちの図形の
                // 集まり」として組む設計なので、1つだけ書き出すと図の
                // 一部しか保存できない(2026-08-13、台帳「SmartArt
                // 右クリック『画像として保存』」)
                let mut idx: Vec<usize> = std::iter::once(i)
                    .chain(self.shape_multi.iter().copied())
                    .collect();
                idx.sort_unstable();
                idx.dedup();
                idx.retain(|&k| k < self.sheet().shapes_new.len());
                let svg = self.shapes_svg(&idx);
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("SVG", &["svg"])
                    .set_file_name("figure.svg")
                    .save_file()
                else {
                    self.status = ui::t!("save_cancelled").into();
                    return;
                };
                self.status = match std::fs::write(&path, svg) {
                    Ok(_) => ui::tf!("saved_svg", path.display().to_string()).into(),
                    Err(e) => ui::tf!("cant_save", e.to_string()).into(),
                };
            }
            // 詳細設定 = 右の設定パネル(選択中はいつも出ている)
            "sh-settings" => {
                // The shape is selected, so the right panel shows its settings: open it
                self.right_open = true;
                self.status = ui::t!("settings_shape_settings_panel").into();
            }
            _ => {}
        }
    }

    /// Puts the selected picture back to the size of its pixels (Euro-Office's "Actual Size").
    pub(crate) fn image_actual_size(&mut self) {
        let Some(i) = self.img_sel else { return };
        let Some(im) = self.img_ref(i) else { return };
        let Some((w, h)) = ops::image_px(&im.data) else {
            self.status = ui::t!("cant_read_image_choose").into();
            return;
        };
        self.checkpoint();
        let Some(im) = self.img_mut(i) else { return };
        im.width_px = w as f32;
        im.height_px = h as f32;
        self.dirty = true;
        self.status = ui::t!("rp_image_settings_set").into();
    }

    /// Sets the width (or the height) of the selected picture in centimetres and keeps its
    /// proportions (Euro-Office's picture panel keeps them while the chain is on). One undo step.
    pub(crate) fn image_resize(&mut self, width: bool, cm: f32) {
        let Some(i) = self.img_sel else { return };
        let Some(im) = self.img_ref(i) else { return };
        let px_ = (cm * 96.0 / 2.54).clamp(8.0, 4000.0);
        let (w, h) = (im.width_px.max(1.0), im.height_px.max(1.0));
        let (nw, nh) = if width { (px_, h * px_ / w) } else { (w * px_ / h, px_) };
        self.checkpoint();
        let Some(im) = self.img_mut(i) else { return };
        im.width_px = nw;
        im.height_px = nh;
        self.dirty = true;
        self.status = ui::t!("rp_image_settings_set").into();
    }

    /// 選択中の図形に手を入れる(undo 1手ぶんを刻んで)。設定パネルが使う
    pub(crate) fn shape_edit(&mut self, f: impl FnOnce(&mut book::SheetShape)) {
        let Some(i) = self.shape_sel else { return };
        if self.sheet().shapes_new.len() <= i {
            return;
        }
        self.checkpoint();
        f(&mut self.sheet_mut().shapes_new[i]);
        self.dirty = true;
    }

    /// 図形を格子の絶対 px の位置へ置き直す(アンカーのセル+ずらしに直す)。
    /// 整列・分布が使う。置き先が画面に無ければ動かさない(黙って飛ばさない)
    pub(crate) fn place_shape_px(&mut self, i: usize, nx: f32, ny: f32) -> bool {
        if let (Some(c), Some(r)) = (self.col_at(nx.max(self.head_w())), self.row_at(ny.max(self.head_h()))) {
            let at = Pos::new(r, c);
            let z = self.zoom.max(0.01);
            if let Some((cx0, cy0)) = self.cell_origin_px(at) {
                let sp = &mut self.sheet_mut().shapes_new[i];
                sp.at = at;
                sp.dx_px = (nx - cx0).max(0.0) / z;
                sp.dy_px = (ny - cy0).max(0.0) / z;
                return true;
            }
        }
        false
    }

    /// 整列と分布(Ctrl+クリックで束ねた図形へ)。整列は2個から、分布は3個から。
    /// 基準は束の外接の箱(本家の「選択した図形に合わせる」と同じ)
    /// **図形を束ねる / 束を解く。**
    ///
    /// 2026-08-29 発注者「グループ化」。束ねた図形は、1つ選ぶと全部が
    /// 選ばれ、動かすと一緒に動きます。xlsx へは本物の group
    /// (`xdr:grpSp`)で書くので、Excel でも束として開けます。
    ///
    /// 選んだ図形が全部同じ束なら**解きます**(本家と同じ入切の作り)。
    pub(crate) fn shape_group(&mut self) {
        let mut idx: Vec<usize> = self
            .shape_sel
            .into_iter()
            .chain(self.shape_multi.iter().copied())
            .collect();
        idx.sort_unstable();
        idx.dedup();
        idx.retain(|&i| i < self.sheet().shapes_new.len());
        let now_at: Vec<u32> = idx.iter().map(|&i| self.sheet().shapes_new[i].group).collect();
        // 1つの束を選んでいるなら、それを解きます
        let ungroup = now_at.first().copied().unwrap_or(0) != 0 && now_at.iter().all(|g| *g == now_at[0]);
        if !ungroup && idx.len() < 2 {
            self.status = ui::tf!("select_more_shapes_first", 2).into();
            return;
        }
        self.checkpoint();
        let g = if ungroup {
            0
        } else {
            // 使われていない番号を1つ選びます
            self.sheet().shapes_new.iter().map(|s| s.group).max().unwrap_or(0) + 1
        };
        for &i in &idx {
            self.sheet_mut().shapes_new[i].group = g;
        }
        self.dirty = true;
        self.status = if ungroup {
            ui::tf!("ungrouped_shapes", idx.len()).into()
        } else {
            ui::tf!("grouped_shapes", idx.len()).into()
        };
    }

    /// その図形と**同じ束の図形の番号**(束ねていなければ自分だけ)
    pub(crate) fn shape_group_idx(&self, i: usize) -> Vec<usize> {
        let g = match self.sheet().shapes_new.get(i) {
            Some(sp) if sp.group != 0 => sp.group,
            _ => return vec![i],
        };
        self.sheet()
            .shapes_new
            .iter()
            .enumerate()
            .filter(|(_, s)| s.group == g)
            .map(|(k, _)| k)
            .collect()
    }

    pub(crate) fn shape_align(&mut self, id: &str) {
        let mut idx: Vec<usize> = self
            .shape_sel
            .into_iter()
            .chain(self.shape_multi.iter().copied())
            .collect();
        idx.sort_unstable();
        idx.dedup();
        idx.retain(|&i| i < self.sheet().shapes_new.len());
        // (番号, x, y, w, h)。画面に見えている(=位置が測れる)ものだけ
        let mut items: Vec<(usize, f32, f32, f32, f32)> = Vec::new();
        for &i in &idx {
            let sp = &self.sheet().shapes_new[i];
            if let Some((sx, sy, w, h)) = self.shape_rect(sp) {
                items.push((i, sx, sy, w, h));
            }
        }
        let need = if id.starts_with("sh-dist") { 3 } else { 2 };
        if items.len() < need {
            self.status = ui::tf!(
                "select_more_shapes_first",
                need
            )
            .into();
            return;
        }
        self.checkpoint();
        let min_x = items.iter().map(|it| it.1).fold(f32::MAX, f32::min);
        let max_r = items.iter().map(|it| it.1 + it.3).fold(f32::MIN, f32::max);
        let min_y = items.iter().map(|it| it.2).fold(f32::MAX, f32::min);
        let max_b = items.iter().map(|it| it.2 + it.4).fold(f32::MIN, f32::max);
        let mut moves: Vec<(usize, f32, f32)> = Vec::new();
        match id {
            "sh-al-l" => moves.extend(items.iter().map(|&(i, _, y, _, _)| (i, min_x, y))),
            "sh-al-r" => {
                moves.extend(items.iter().map(|&(i, _, y, w, _)| (i, max_r - w, y)))
            }
            "sh-al-c" => {
                let c = (min_x + max_r) / 2.0;
                moves.extend(items.iter().map(|&(i, _, y, w, _)| (i, c - w / 2.0, y)));
            }
            "sh-al-t" => moves.extend(items.iter().map(|&(i, x, _, _, _)| (i, x, min_y))),
            "sh-al-b" => {
                moves.extend(items.iter().map(|&(i, x, _, _, h)| (i, x, max_b - h)))
            }
            "sh-al-m" => {
                let m = (min_y + max_b) / 2.0;
                moves.extend(items.iter().map(|&(i, x, _, _, h)| (i, x, m - h / 2.0)));
            }
            // 分布: 端の2つは留め、間の隙間を等しく
            "sh-dist-h" => {
                items.sort_by(|a, b| a.1.total_cmp(&b.1));
                let sum_w: f32 = items.iter().map(|it| it.3).sum();
                let gap = ((max_r - min_x) - sum_w) / (items.len() - 1) as f32;
                let mut x = min_x;
                for &(i, _, y, w, _) in &items {
                    moves.push((i, x, y));
                    x += w + gap;
                }
            }
            "sh-dist-v" => {
                items.sort_by(|a, b| a.2.total_cmp(&b.2));
                let sum_h: f32 = items.iter().map(|it| it.4).sum();
                let gap = ((max_b - min_y) - sum_h) / (items.len() - 1) as f32;
                let mut y = min_y;
                for &(i, x, _, _, h) in &items {
                    moves.push((i, x, y));
                    y += h + gap;
                }
            }
            _ => return,
        }
        let mut n = 0usize;
        for (i, nx, ny) in moves {
            n += self.place_shape_px(i, nx, ny) as usize;
        }
        self.dirty = true;
        self.status = match id {
            "sh-al-l" => ui::tf!("aligned_left", n).into(),
            "sh-al-c" => ui::tf!("centred_horizontally", n).into(),
            "sh-al-r" => ui::tf!("aligned_right", n).into(),
            "sh-al-t" => ui::tf!("aligned_top", n).into(),
            "sh-al-m" => ui::tf!("centred_vertically", n).into(),
            "sh-al-b" => ui::tf!("aligned_bottom", n).into(),
            "sh-dist-h" => ui::tf!("spread_evenly_across", n).into(),
            _ => ui::tf!("spread_evenly_down", n).into(),
        };
    }

    /// 選択中の図形の回転の取っ手の中心(格子px)。折れ線ものには無い
    pub(crate) fn shape_rot_handle(&self, i: usize) -> Option<(f32, f32)> {
        let sp = self.sheet().shapes_new.get(i)?;
        if matches!(
            sp.kind.as_str(),
            "spark" | "spark-col" | "spark-wl" | "ink" | "marker"
        ) {
            return None;
        }
        let (sx, sy, w, _) = self.shape_rect(sp)?;
        Some((sx + w / 2.0, sy - 18.0))
    }

    /// 回転ドラッグ。真上が0度、ポインタの向きへ時計回り。Shift で15度刻み
    pub(crate) fn shape_rotate_at(&mut self, x: f32, y: f32, snap: bool) {
        let Some(i) = self.shape_rot else { return };
        self.moved_step();
        let Some(sp) = self.sheet().shapes_new.get(i) else { return };
        let Some((sx, sy, w, h)) = self.shape_rect(sp) else { return };
        let (ccx, ccy) = (sx + w / 2.0, sy + h / 2.0);
        let mut deg = (x - ccx).atan2(-(y - ccy)).to_degrees();
        if snap {
            deg = (deg / 15.0).round() * 15.0;
        }
        let deg = deg.rem_euclid(360.0);
        let sp = &mut self.sheet_mut().shapes_new[i];
        if (sp.rot - deg).abs() > 0.01 {
            sp.rot = deg;
            self.dirty = true;
            self.status = ui::tf!("rotation", format!("{deg:.0}")).into();
        }
    }

    /// 図形のドラッグ(移動 or 右下の掴みで大きさ変更)。
    ///
    /// **Shift を押している間は縛る**(2026-08-13、台帳
    /// ManipulateObjects) — 大きさ変更は縦横の比を保ち、移動は横か縦の
    /// どちらかだけに。**どちらに縛るかは、動かした量の大きいほう**で決める
    pub(crate) fn shape_drag_at(&mut self, x: f32, y: f32, shift: bool) {
        let Some((i, (gx, gy), (ox, oy), resize)) = self.shape_drag else { return };
        self.moved_step();
        if self.sheet().shapes_new.len() <= i {
            return;
        }
        if resize {
            let z = self.zoom.max(0.01);
            let sp = &mut self.sheet_mut().shapes_new[i];
            let ratio = if sp.width_px > 0.0 { sp.height_px / sp.width_px } else { 1.0 };
            sp.width_px = ((x - ox) / z).max(16.0);
            sp.height_px = if shift {
                (sp.width_px * ratio).max(16.0)
            } else {
                ((y - oy) / z).max(16.0)
            };
            let (w, h) = (sp.width_px, sp.height_px);
            self.dirty = true;
            self.status = ui::tf!("size_px", w, h).into();
        } else {
            // 移動: 掴んだときのずれを保って、左上の来るセルに留め直す。
            // **留め方は place_shape_px に1本化**(整列・分布・Ctrl+矢印と同じ道)
            let before = {
                let sp = &self.sheet().shapes_new[i];
                (sp.at, sp.dx_px, sp.dy_px)
            };
            let (mut mx, mut my) = (x - gx, y - gy);
            if shift {
                // 横か縦か、動かした量の大きいほうだけ通す
                if mx.abs() >= my.abs() {
                    my = 0.0;
                } else {
                    mx = 0.0;
                }
            }
            if self.place_shape_px(i, ox + mx, oy + my) {
                // **束ねた図形は一緒に動きます**(2026-08-29)。掴んだ図形が
                // 動いた分だけ、同じ束の他の図形もずらします
                let motion = {
                    let sp = &self.sheet().shapes_new[i];
                    let (sx, sy) = self.cell_origin_px(sp.at).unwrap_or((0.0, 0.0));
                    let (bx, by) = self.cell_origin_px(before.0).unwrap_or((0.0, 0.0));
                    let z = self.zoom;
                    (sx + sp.dx_px * z - (bx + before.1 * z), sy + sp.dy_px * z - (by + before.2 * z))
                };
                if motion.0.abs() > 0.01 || motion.1.abs() > 0.01 {
                    for k in self.shape_group_idx(i) {
                        if k == i {
                            continue;
                        }
                        let old_one = {
                            let sp = &self.sheet().shapes_new[k];
                            self.shape_rect(sp).map(|(x, y, _, _)| (x, y))
                        };
                        if let Some((px, py)) = old_one {
                            self.place_shape_px(k, px + motion.0, py + motion.1);
                        }
                    }
                }
                let sp = &self.sheet().shapes_new[i];
                if sp.at != before.0
                    || (sp.dx_px - before.1).abs() > 0.5
                    || (sp.dy_px - before.2).abs() > 0.5
                {
                    let at = sp.at;
                    self.dirty = true;
                    self.status = ui::tf!("shape_anchored", at.a1()).into();
                }
            }
        }
    }

    /// いま選んでいる図形を **1px** 動かす。Ctrl+矢印から呼ぶ。
    ///
    /// **図形を選んでいる間だけ** Ctrl+矢印を奪う(2026-08-13 発注者)。
    /// 素の Ctrl+矢印は「データの端へ」で、表の仕事の芯なので、
    /// 選んでいないときは触らない。動かしたら true — 呼んだ側は
    /// 「端へ」をやめる
    pub(crate) fn nudge_shape(&mut self, dx: f32, dy: f32) -> bool {
        if self.shape_sel.is_none() && self.rsel.is_some() {
            return self.nudge_rshape(dx, dy);
        }
        let Some(i) = self.shape_sel else { return false };
        if self.sheet().shapes_new.len() <= i {
            return false;
        }
        let sp = &self.sheet().shapes_new[i];
        let (at, ox, oy) = (sp.at, sp.dx_px, sp.dy_px);
        let Some((cx0, cy0)) = self.cell_origin_px(at) else { return false };
        let z = self.zoom;
        if self.place_shape_px(i, cx0 + ox * z + dx, cy0 + oy * z + dy) {
            let sp = &self.sheet().shapes_new[i];
            let (nat, ndx, ndy) = (sp.at, sp.dx_px, sp.dy_px);
            if nat != at || (ndx - ox).abs() * z > 0.01 || (ndy - oy).abs() * z > 0.01 {
                self.dirty = true;
                self.status = ui::tf!("shape_anchored", nat.a1()).into();
            }
        }
        // **1px でも「動かした」と答える。** 左上の端に張り付いて動けなくても、
        // カーソルが表の端まで飛んでいくよりは良い(選んでいるのは図形なので)
        true
    }

    /// 絞り込みに一致する行(見出し行 0 は常に入れる)。
    /// オートフィルタで残る行か。範囲の外と見出し行は常に残す
    pub(crate) fn filter_keeps(&self, r: u32) -> bool {
        // A row stays when every filter that holds it keeps it
        self.filters().all(|f| self.one_filter_keeps(f, r))
    }

    fn one_filter_keeps(&self, f: &AutoFilter, r: u32) -> bool {
        let (a, b) = f.range;
        if r <= a.row || r > b.row {
            return true;
        }
        if self.is_large() || self.filter_file_rows {
            // The rows the filter hides were worked out for the whole table when it changed, or
            // are the file's own
            return !self.sheet().filter_hidden.contains(&r);
        }
        for (col, hide) in &f.hide {
            let v = crate::filtio::filter_text(self.sheet().get(Pos::new(r, *col)), self.book.date1904);
            if hide.contains(&v) {
                return false;
            }
        }
        for (col, cond) in &f.conds {
            if !cond.keeps(self.sheet().get(Pos::new(r, *col))) {
                return false;
            }
        }
        true
    }

    /// 絞り込みで隠れている行を、評価器(`SUBTOTAL` / `AGGREGATE`)に届ける。
    ///
    /// 絞り込みは画面の側(`auto_filter`)だけが持っていて、式からは
    /// 見えませんでした。`Sheet::filter_hidden` に写し、変わっていれば
    /// 計算し直します。絞り込みは1枚のシートにしか掛からないので、
    /// ほかのシートの集合は空にします(シートを切り替えると絞り込みは
    /// 解かれるため、古い集合が残らないように)。
    pub(crate) fn sync_filter_hidden(&mut self) {
        // Every call but the ones of opening a file and of leaving a sheet is the work of a
        // filter change: the rows are worked out again
        self.filter_file_rows = false;
        self.sync_filter_rows();
    }

    /// Stores the filter of the sheet and sets the hidden rows. While `filter_file_rows` is set
    /// (a file was opened or a sheet shown and no filter command was given since) the rows are
    /// the ones the file hides, as Euro-Office and Excel keep them until Reapply.
    pub(crate) fn sync_filter_rows(&mut self) {
        let mut set = std::collections::BTreeSet::new();
        let mut kept: Vec<u32> = Vec::new();
        *self.filter_vals_cache.borrow_mut() = None;
        if self.filter_file_rows && !self.is_large() {
            set = self.sheet().filter_hidden.clone();
        } else if self.filter_active() {
            if self.is_large() {
                // polars works out the rows; no cell is read
                (set, kept) = self.large_filter_rows();
            } else {
                for f in self.filters() {
                    for r in (f.range.0.row + 1)..=f.range.1.row {
                        if !self.filter_keeps(r) {
                            set.insert(r);
                        }
                    }
                }
            }
        }
        self.large_kept = kept;
        let active = self.active;
        // A sheet that is not shown keeps the rows its own filter hides (the file's, or the
        // ones the screen stored when the sheet was left)
        let keeps = |s: &book::Sheet| s.filter.is_some() || !s.table_filters.is_empty();
        let changed = self.book.sheets.iter().enumerate().any(|(i, s)| {
            if i == active { s.filter_hidden != set } else { !keeps(s) && !s.filter_hidden.is_empty() }
        });
        if changed {
            // The set of a large table can hold a million rows: it is moved, not copied
            let mut set = Some(set);
            for (i, s) in self.book.sheets.iter_mut().enumerate() {
                if i == active {
                    s.filter_hidden = set.take().unwrap_or_default()
                } else if !keeps(s) {
                    s.filter_hidden.clear()
                }
            }
            crate::recalc_book(&mut self.book, active);
        }
        self.store_filter();
        self.clamp_view_to_filter();
    }

    /// A filter that leaves nothing at or below the top row of the window would show an empty
    /// grid: the window goes back to the top then.
    fn clamp_view_to_filter(&mut self) {
        if !self.filter_active() || self.view.row == 0 {
            return;
        }
        let start = self.view.row;
        let any = if self.is_large() {
            self.large_kept.last().is_some_and(|r| *r >= start)
        } else {
            let (rows, _) = self.sheet().extent();
            let last = self.filters().map(|f| f.range.1.row + 1).max().unwrap_or(0);
            (start..rows.max(last)).any(|r| self.filter_keeps(r))
        };
        if !any {
            self.view.row = 0;
        }
    }

    /// 絞り込みが実際に効いているか(どれかの列で値を隠している)
    /// With a filter applied, what is done to a range leaves the rows that are hidden alone
    /// (Euro-Office: `bIsExcludeHiddenRows`, for every action but paste). The filter counts when
    /// it is the sheet's own or holds the cursor.
    pub(crate) fn row_left_alone(&self, r: u32) -> bool {
        let applied = self.filters().enumerate().any(|(i, f)| {
            let (a, b) = f.range;
            (!f.hide.is_empty() || !f.conds.is_empty())
                && (i == 0 || (a.row..=b.row).contains(&self.cursor.row) && (a.col..=b.col).contains(&self.cursor.col))
        });
        applied && (self.sheet().row_hidden.contains(&r) || self.sheet().filter_hidden.contains(&r))
    }

    pub(crate) fn filter_active(&self) -> bool {
        self.filters().any(|f| !f.hide.is_empty() || !f.conds.is_empty())
    }

    /// 絞り込みの「n 行中 m 行を表示」(範囲のデータ行で数える)
    pub(crate) fn filter_counts(&self) -> Option<(u32, u32)> {
        let f = self.auto_filter.as_ref()?;
        if f.hide.is_empty() && f.conds.is_empty() {
            return None;
        }
        let (a, b) = f.range;
        let total = b.row - a.row;
        if self.is_large() {
            // The hidden rows are all inside the table: no pass over the rows at every redraw
            let hidden = self.sheet().filter_hidden.len() as u32;
            return Some((total, total.saturating_sub(hidden)));
        }
        let hidden = self.sheet().filter_hidden.range(a.row + 1..=b.row).count() as u32;
        Some((total, total.saturating_sub(hidden)))
    }

    /// ▼のパネルに出す値の一覧(値, 件数)。**他の列の絞り込みは効かせたまま**
    /// この列の値を数える(Excel の作法)。1,000 種で切り、切ったら true
    pub(crate) fn filter_values(&self, col: u32) -> (Vec<(String, usize)>, bool) {
        let Some(f) = &self.auto_filter else { return (Vec::new(), false) };
        if self.is_large() {
            return self.large_filter_values(col);
        }
        let (a, b) = f.range;
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        // The number behind a text that is shown (a date is listed by its date, not as text)
        let mut values: std::collections::BTreeMap<String, f64> = Default::default();
        for r in (a.row + 1)..=b.row {
            if self.sheet().row_hidden.contains(&r) {
                continue;
            }
            let mut ok = true;
            for (c2, hide) in &f.hide {
                if *c2 == col {
                    continue;
                }
                let v = crate::filtio::filter_text(self.sheet().get(Pos::new(r, *c2)), self.book.date1904);
                if hide.contains(&v) {
                    ok = false;
                    break;
                }
            }
            for (c2, cond) in &f.conds {
                if *c2 != col && !cond.keeps(self.sheet().get(Pos::new(r, *c2))) {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            let cell = self.sheet().get(Pos::new(r, col));
            let v = crate::filtio::filter_text(cell, self.book.date1904);
            if let Some(Value::Number(n)) = cell.map(|c| &c.value) {
                values.insert(v.clone(), *n);
            }
            *counts.entry(v).or_default() += 1;
        }
        list_kinds(counts, &values, 1000)
    }
}

/// The kinds of value of the filter window: the first `max` of `counts` (cut when there are
/// more, which is the second answer), numbers in the order of their value. `values` holds the
/// number behind a text that stands for a number.
pub(crate) fn list_kinds(
    counts: std::collections::BTreeMap<String, usize>,
    values: &std::collections::BTreeMap<String, f64>,
    max: usize,
) -> (Vec<(String, usize)>, bool) {
    let cut = counts.len() > max;
    let mut v: Vec<(String, usize)> = counts.into_iter().take(max).collect();
    // Euro-Office lists numbers by value, not as text (4, 7, 9, 10, 12, ...)
    let nums: Option<Vec<f64>> = v.iter()
        .map(|(k, _)| if k.is_empty() { Some(f64::NEG_INFINITY) } else { values.get(k).copied().or_else(|| k.replace(',', "").parse().ok()) })
        .collect();
    if let Some(n) = nums {
        let mut idx: Vec<usize> = (0..v.len()).collect();
        idx.sort_by(|a, b| n[*a].total_cmp(&n[*b]));
        v = idx.into_iter().map(|i| v[i].clone()).collect();
    }
    (v, cut)
}

impl Calc {
    /// ポイント編集の取っ手を全部あげる(格子px)。
    ///
    /// **描く側と押す側で同じ表を使う。** 別々に持つと、見えている丸と
    /// 当たり判定がずれる — 回転の取っ手で一度その形を踏んでいる。
    /// 返りは (点の番号, 種類, x, y)。制御点は**その点が持っているときだけ**
    pub(crate) fn point_handles(&self, i: usize) -> Vec<(usize, PtHandle, f32, f32)> {
        let Some(sp) = self.sheet().shapes_new.get(i) else { return Vec::new() };
        let Some((ox, oy, w, h)) = self.shape_rect(sp) else { return Vec::new() };
        let (w, h) = (w.max(1.0), h.max(1.0));
        let ex = |p: (f32, f32)| (ox + p.0 * w, oy + p.1 * h);
        let mut out = Vec::new();
        for (k, pp) in sp.points.iter().enumerate() {
            let (x, y) = ex(pp.at);
            out.push((k, PtHandle::Vertex, x, y));
            if let Some(c) = pp.c_in {
                let (x, y) = ex(c);
                out.push((k, PtHandle::CtrlIn, x, y));
            }
            if let Some(c) = pp.c_out {
                let (x, y) = ex(c);
                out.push((k, PtHandle::CtrlOut, x, y));
            }
        }
        out
    }

    /// その場所にある取っ手(近い順に1つ)。掴む半径は 7px
    pub(crate) fn point_hit(&self, i: usize, x: f32, y: f32) -> Option<(usize, PtHandle)> {
        let mut best: Option<(f32, usize, PtHandle)> = None;
        for (k, kind, hx, hy) in self.point_handles(i) {
            let d = (hx - x).powi(2) + (hy - y).powi(2);
            if d <= 49.0 && best.map(|(bd, _, _)| d < bd).unwrap_or(true) {
                best = Some((d, k, kind));
            }
        }
        best.map(|(_, k, kind)| (k, kind))
    }

    /// つまんだ取っ手を動かす。座標は格子px → 図形の中の 0..1 へ直す
    pub(crate) fn point_drag_at(&mut self, x: f32, y: f32) {
        let Some(i) = self.point_edit else { return };
        let Some((k, kind)) = self.pt_drag else { return };
        self.moved_step();
        let Some(sp) = self.sheet().shapes_new.get(i) else { return };
        let Some((ox, oy, w, h)) = self.shape_rect(sp) else { return };
        let (w, h) = (w.max(1.0), h.max(1.0));
        // **枠の外へは出さない。** 0..1 の外に出ると、xlsx の 10000 目盛りで
        // 負や桁あふれになり、Excel が形を描けなくなる
        let nx = ((x - ox) / w).clamp(0.0, 1.0);
        let ny = ((y - oy) / h).clamp(0.0, 1.0);
        let sp = &mut self.sheet_mut().shapes_new[i];
        let Some(pp) = sp.points.get_mut(k) else { return };
        match kind {
            PtHandle::Vertex => {
                // 頂点を動かすと、その点が持つ制御点も一緒に動く —
                // 曲がり方を保ったまま形だけ動かせる(Illustrator と同じ作法)
                let (dx, dy) = (nx - pp.at.0, ny - pp.at.1);
                pp.at = (nx, ny);
                if let Some(c) = &mut pp.c_in {
                    *c = (c.0 + dx, c.1 + dy);
                }
                if let Some(c) = &mut pp.c_out {
                    *c = (c.0 + dx, c.1 + dy);
                }
            }
            PtHandle::CtrlIn => pp.c_in = Some((nx, ny)),
            PtHandle::CtrlOut => pp.c_out = Some((nx, ny)),
        }
        self.dirty = true;
    }

    /// 頂点を足す/外す(Ctrl+クリック)。
    ///
    /// 取っ手の上なら**外す**、線の上なら**そこへ足す**。
    /// 点が2つのときは外させない — 線でなくなる
    pub(crate) fn point_add_or_remove(&mut self, x: f32, y: f32) -> bool {
        let Some(i) = self.point_edit else { return false };
        if let Some((k, PtHandle::Vertex)) = self.point_hit(i, x, y) {
            let n = self.sheet().shapes_new[i].points.len();
            if n <= 2 {
                self.status = ui::t!("no_fewer_than_line").into();
                return true;
            }
            self.checkpoint();
            self.sheet_mut().shapes_new[i].points.remove(k);
            self.dirty = true;
            self.status = ui::t!("removed_one_vertex").into();
            return true;
        }
        // 線の上: いちばん近い区間の真ん中へ足す
        let Some(sp) = self.sheet().shapes_new.get(i) else { return false };
        let Some((ox, oy, w, h)) = self.shape_rect(sp) else { return false };
        let (w, h) = (w.max(1.0), h.max(1.0));
        let mut best: Option<(f32, usize)> = None;
        for k in 1..sp.points.len() {
            let a = sp.points[k - 1].at;
            let b = sp.points[k].at;
            let (ax, ay) = (ox + a.0 * w, oy + a.1 * h);
            let (bx, by) = (ox + b.0 * w, oy + b.1 * h);
            // 点と線分の距離(曲がりは見ない — 足す先は区間で足りる)
            let (vx, vy) = (bx - ax, by - ay);
            let len2 = vx * vx + vy * vy;
            let t = if len2 > 0.0 {
                (((x - ax) * vx + (y - ay) * vy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let d = (ax + vx * t - x).powi(2) + (ay + vy * t - y).powi(2);
            if d <= 64.0 && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                best = Some((d, k));
            }
        }
        let Some((_, k)) = best else { return false };
        self.checkpoint();
        let sp = &mut self.sheet_mut().shapes_new[i];
        let a = sp.points[k - 1].at;
        let b = sp.points[k].at;
        sp.points.insert(
            k,
            book::PathPoint::at((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
        );
        self.dirty = true;
        self.status = ui::t!("added_one_vertex").into();
        true
    }

    /// その点の曲がりを入切する(取っ手をダブルクリック相当)。
    /// 曲げるときは、両隣へ向けて 1/3 の所に制御点を置く
    pub(crate) fn point_toggle_curve(&mut self, k: usize) {
        let Some(i) = self.point_edit else { return };
        let Some(sp) = self.sheet().shapes_new.get(i) else { return };
        let n = sp.points.len();
        if k >= n {
            return;
        }
        let cur = sp.points[k];
        let prev = sp.points[k.saturating_sub(1)].at;
        let next = sp.points[(k + 1).min(n - 1)].at;
        self.checkpoint();
        let pp = &mut self.sheet_mut().shapes_new[i].points[k];
        if pp.c_in.is_some() || pp.c_out.is_some() {
            pp.c_in = None;
            pp.c_out = None;
            self.status = ui::t!("made_point_corner").into();
        } else {
            let a = cur.at;
            pp.c_in = Some((a.0 + (prev.0 - a.0) / 3.0, a.1 + (prev.1 - a.1) / 3.0));
            pp.c_out = Some((a.0 + (next.0 - a.0) / 3.0, a.1 + (next.1 - a.1) / 3.0));
            self.status = ui::t!("made_point_curve").into();
        }
        self.dirty = true;
    }
}

impl Calc {
    /// 図形どうしの足し引き(台帳「図形のブール演算」、2026-08-13)。
    ///
    /// **2つ選んでいるときだけ。** 主(`shape_sel`)から控え(`shape_multi`)を
    /// 引く、という向きにする — 「どちらから引くか」を選べないと減算が使えない。
    pub(crate) fn shapes_boolean(&mut self, op: book::BoolOp) {
        use book::{combine, outline, to_points, BoolOp};
        let (Some(a), Some(&b)) = (self.shape_sel, self.shape_multi.first()) else {
            self.status = ui::t!("select_two_shapes_ctrl").into();
            return;
        };
        let (Some(sa), Some(sb)) = (
            self.sheet().shapes_new.get(a).cloned(),
            self.sheet().shapes_new.get(b).cloned(),
        ) else {
            return;
        };
        // **輪郭を出せない形は断る。** 黙って四角で計算しない
        let (Some(oa), Some(ob)): (Option<Polylines>, Option<Polylines>) = (
            outline(&sa.kind, &sa.points),
            outline(&sb.kind, &sb.points),
        ) else {
            self.status =
                ui::t!("shape_cannot_combined_outline").into();
            return;
        };
        // 2つ目を1つ目の枠の目盛りへ 直す(画面の px を経由する)
        let (Some((ax, ay)), Some((bx, by))) = (
            self.cell_origin_px(sa.at),
            self.cell_origin_px(sb.at),
        ) else {
            return;
        };
        let z = self.zoom;
        let (ax, ay) = (ax + sa.dx_px * z, ay + sa.dy_px * z);
        let (bx, by) = (bx + sb.dx_px * z, by + sb.dy_px * z);
        let (aw, ah) = ((sa.width_px * z).max(1.0), (sa.height_px * z).max(1.0));
        let (bw, bh) = ((sb.width_px * z).max(1.0), (sb.height_px * z).max(1.0));
        let ob: Vec<Vec<(f32, f32)>> = ob
            .iter()
            .map(|c| {
                c.iter()
                    .map(|&(x, y)| {
                        // b の 0..1 → 画面 px → a の 0..1
                        (((bx + x * bw) - ax) / aw, ((by + y * bh) - ay) / ah)
                    })
                    .collect()
            })
            .collect();
        let res = combine(&oa, &ob, op);
        if res.is_empty() {
            self.status = ui::t!("nothing_left_not_overlap").into();
            return;
        }
        self.checkpoint();
        let pts = to_points(&res);
        {
            let sp = &mut self.sheet_mut().shapes_new[a];
            sp.kind = "path".into();
            sp.points = pts;
            // Rotation and flipping are not baked into the outline, so they are dropped
            // (leaving them on would apply them twice). **The status bar says that they
            // were dropped.**
            sp.rot = 0.0;
            sp.flip_h = false;
            sp.flip_v = false;
        }
        // 引かれた側は消える(結合・交差・減算のどれでも1つになる)
        let keep = a - usize::from(b < a);
        self.sheet_mut().shapes_new.remove(b);
        self.shape_sel = Some(keep);
        self.shape_multi.clear();
        self.dirty = true;
        let name = match op {
            BoolOp::Union => ui::t!("union"),
            BoolOp::Intersect => ui::t!("intersect"),
            BoolOp::Subtract => ui::t!("subtract"),
        };
        self.status = ui::tf!(
            "done_turned_into_outline",
            name
        )
        .into();
    }
}

impl Calc {
    /// 表のデザイン「フィルタのボタン」。カーソルの居る表の `filter` を入切します
    /// (手引き `docs/ja/commands/表のデザイン/フィルタのボタン.adoc`)。
    ///
    /// 入れると、表の範囲(見出し行から、合計行の手前まで)に絞り込みを張り、
    /// 見出しに ▼ が出ます。切ると、その表に張ってあった絞り込みを外します。
    /// 旗は表オブジェクトの物なので、xlsx には `<autoFilter>` として残ります
    /// (前は データタブの絞り込みを呼ぶだけで、保存すると消えていました)
    pub(crate) fn table_filter_toggle(&mut self) {
        self.commit();
        let p = self.cursor;
        let Some(i) = self.sheet().tables.iter().position(|t| t.contains(p)) else {
            self.status = ui::t!("put_cursor_inside_table").into();
            return;
        };
        self.checkpoint();
        let t = &mut self.book.sheets[self.active].tables[i];
        t.filter = !t.filter;
        let (on, name) = (t.filter, t.name.clone());
        self.apply_table_filter(i);
        self.dirty = true;
        self.status = if on {
            ui::tf!("table_filter_buttons_shown", name)
        } else {
            ui::tf!("table_filter_buttons_hidden", name)
        }
        .into();
    }

    /// 表 `i` の `filter` の値どおりに ▼(auto_filter)を張る・外す。
    /// 表を作るとき(`make_table`)と入切(`table_filter_toggle`)の両方が
    /// ここを通ります。合計行があれば、その1つ上までを範囲にします
    pub(crate) fn apply_table_filter(&mut self, i: usize) {
        let t = &self.book.sheets[self.active].tables[i];
        let (on, a, b) = (t.filter, t.a, t.b);
        let last = if t.totals && b.row > a.row { b.row - 1 } else { b.row };
        // The other filters stay: each table has its own buttons and criteria
        if on {
            let range = (a, Pos::new(last, b.col));
            if let Some(f) = self.auto_filter.as_mut().filter(|f| f.range.0 == a) {
                f.range = range;
            } else if let Some(f) = self.more_filters.iter_mut().find(|f| f.range.0 == a) {
                f.range = range;
            } else {
                self.add_filter(AutoFilter { range, hide: Default::default(), conds: Default::default() });
            }
        } else if self.auto_filter.as_ref().is_some_and(|f| f.range.0 == a) {
            self.drop_focused_filter();
        } else {
            self.more_filters.retain(|f| f.range.0 != a);
        }
        self.sync_filter_hidden();
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    /// A shape the file had (a SmartArt's shape, a Fontwork display copy) is
    /// not hit as a shape of the app, so it cannot be dragged, resized,
    /// edited or deleted; the click is answered by the status text
    #[gpui::test]
    fn a_received_shape_cannot_be_selected_and_the_click_is_answered(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let at = Pos::new(2, 2);
            let shape = |kept| book::SheetShape { at, width_px: 60.0, height_px: 30.0, kind: "rect".into(), kept, ..Default::default() };
            this.sheet_mut().shapes.push(shape(false));
            this.sheet_mut().shapes.push(shape(true));
            let (ox, oy) = this.cell_origin_px(at).expect("cell is visible");
            assert!(this.shape_at(ox + 10.0, oy + 10.0).is_none(), "a received shape was selected");
            assert!(this.read_image_at(ox + 10.0, oy + 10.0), "the click is not answered");
            assert!(!this.read_image_at(ox + 100.0, oy + 100.0));
            // a shape made in the app is still selected
            this.sheet_mut().shapes_new.push(shape(false));
            assert!(this.shape_at(ox + 10.0, oy + 10.0).is_some());
        });
    }

    /// Selecting a shape takes the selection away from a picture, so that Delete never takes the
    /// picture too
    #[gpui::test]
    fn a_shape_that_is_selected_takes_the_selection_from_a_picture(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            this.sheet_mut().images.push(book::SheetImage {
                file: String::new(),
                look: Default::default(),
                at: Pos::new(2, 1), dx_px: 0.0, dy_px: 0.0, width_px: 60.0, height_px: 40.0, data: vec![1], z: 0,
            });
            this.sheet_mut().shapes_new.push(book::SheetShape {
                at: Pos::new(8, 4), width_px: 60.0, height_px: 40.0, fill: Some("FF0000".into()), ..Default::default()
            });
            let (px_, py) = this.cell_origin_px(Pos::new(2, 1)).unwrap();
            let (sx, sy) = this.cell_origin_px(Pos::new(8, 4)).unwrap();
            for right in [false, true] {
                this.shape_sel = None;
                this.mouse_down_at(px_ + 10.0, py + 10.0, false, false, 1);
                this.mouse_up();
                assert_eq!((this.img_sel, this.shape_sel), (Some(0), None));
                if right {
                    this.right_click_at(sx + 10.0, sy + 10.0);
                } else {
                    this.mouse_down_at(sx + 10.0, sy + 10.0, false, false, 1);
                    this.mouse_up();
                }
                assert_eq!((this.img_sel, this.shape_sel), (None, Some(0)), "right = {right}");
                assert!(!this.delete_selected_image());
                assert!(this.undo_stack.is_empty(), "a click that only selects is no step of Undo");
            }
        });
    }

    /// A picture of the opened file is selected by a click at any zoom, and a drag moves its
    /// anchor in the model (the xlsx writer then rewrites the anchor of the file)
    #[gpui::test]
    fn a_picture_of_the_file_is_selected_and_moved_at_any_zoom(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let at = Pos::new(4, 3);
            this.sheet_mut().images.push(book::SheetImage {
                file: String::new(),
                look: Default::default(),
                at, dx_px: 4.0, dy_px: 2.0, width_px: 120.0, height_px: 80.0, data: vec![1], z: 0,
            });
            for zoom in [0.5f32, 1.0, 2.0] {
                this.zoom = zoom;
                this.img_sel = None;
                let (ox, oy) = this.cell_origin_px(at).expect("cell is visible");
                // The middle of the picture
                let (x, y) = (ox + (4.0 + 60.0) * zoom, oy + (2.0 + 40.0) * zoom);
                assert!(this.image_at(x, y).is_some(), "the picture is not hit at {zoom}");
                assert!(this.image_at(x + 100.0 * zoom, y + 100.0 * zoom).is_none());
                this.mouse_down_at(x, y, false, false, 1);
                assert_eq!(this.img_sel, Some(0), "the picture is not selected at {zoom}");
            }
            // A drag of 3 columns to the right moves the anchor
            this.zoom = 1.0;
            let (ox, oy) = this.cell_origin_px(at).expect("cell is visible");
            let (x, y) = (ox + 64.0, oy + 42.0);
            this.mouse_down_at(x, y, false, false, 1);
            this.image_drag_at(x + 3.0 * 64.0, y, false);
            let im = &this.sheet().images[0];
            assert_eq!(im.at.row, 4);
            assert!(im.at.col >= 5, "the picture did not move: {:?}", im.at);
            // One step, however many moves the drag had
            this.image_drag_at(x + 4.0 * 64.0, y, false);
            this.mouse_up();
            assert_eq!(this.undo_stack.len(), 1);
            this.undo_sheet();
            assert_eq!(this.sheet().images[0].at, at);
            assert!(this.dirty);
        });
    }
}

//! What is drawn over the grid: frames, handles, merged cells, pivot tables
use crate::*;
use crate::view::AUTO_CELL_TEXT;

impl Calc {
    /// The line the pen is drawing
    pub(crate) fn view_ink_preview(&self) -> Vec<gpui::AnyElement> {
        self
            .ink_cur
            .as_ref()
            .map(|pts| {
                let marker = self.tool == Some(1);
                let (sz, col) = if marker {
                    (9.0, rgb(0xFFD54A))
                } else {
                    (2.5, rgb(0x1B1B1B))
                };
                pts.iter()
                    .map(|(x, y)| {
                        div()
                            .absolute()
                            .left(px(x - sz / 2.0))
                            .top(px(y - sz / 2.0))
                            .w(px(sz))
                            .h(px(sz))
                            .rounded_full()
                            .bg(col)
                            .into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The frame and the handles of the selected picture
    pub(crate) fn view_img_frame(&self, chrome: ui::theme::Chrome) -> Option<gpui::AnyElement> {
        self.img_sel.and_then(|i| {
            let im = self.img_ref(i)?;
            let (x, y) = self.cell_origin_px(im.at)?;
            // Pictures scale with the zoom as the cells do
            let z = self.zoom;
            let (x, y) = (x + im.dx_px * z, y + im.dy_px * z);
            Some(
                div()
                    .absolute()
                    .left(px(x - 2.0))
                    .top(px(y - 2.0))
                    .w(px(im.width_px * z + 4.0))
                    .h(px(im.height_px * z + 4.0))
                    .border_2()
                    .border_dashed()
                    .border_color(chrome.accent)
                    .child(
                        div()
                            .absolute()
                            .right(px(-1.0))
                            .bottom(px(-1.0))
                            .w(px(10.0))
                            .h(px(10.0))
                            .bg(chrome.accent)
                            .cursor_nwse_resize(),
                    ),
            )
        })
        .map(|e| e.into_any_element())
    }

    /// The frame of the selected shape of the file
    pub(crate) fn view_rshape_frame(&self, chrome: ui::theme::Chrome) -> Option<gpui::AnyElement> {
        self.rsel.and_then(|i| {
            let (x, y, sw, sh) = self.rshape_rect(i)?;
            Some(
                div()
                    .absolute()
                    .left(px(x - 2.0))
                    .top(px(y - 2.0))
                    .w(px(sw + 4.0))
                    .h(px(sh + 4.0))
                    .border_2()
                    .border_dashed()
                    .border_color(chrome.accent)
                    .child(
                        div()
                            .absolute()
                            .right(px(-1.0))
                            .bottom(px(-1.0))
                            .w(px(10.0))
                            .h(px(10.0))
                            .bg(chrome.accent)
                            .cursor_nwse_resize(),
                    ),
            )
        })
        .map(|e| e.into_any_element())
    }

    /// The frame and the handles of the selected shape
    pub(crate) fn view_shape_frame(&self, chrome: ui::theme::Chrome) -> Option<gpui::AnyElement> {
        self.shape_sel.and_then(|i| {
            let sp = self.sheet().shapes_new.get(i)?;
            let (x, y, sw, sh) = self.shape_rect(sp)?;
            let mut f = div()
                .absolute()
                .left(px(x - 2.0))
                .top(px(y - 2.0))
                .w(px(sw + 4.0))
                .h(px(sh + 4.0))
                .border_2()
                .border_dashed()
                .border_color(chrome.accent)
                .child(
                    div()
                        .absolute()
                        .right(px(-1.0))
                        .bottom(px(-1.0))
                        .w(px(10.0))
                        .h(px(10.0))
                        .bg(chrome.accent)
                        .cursor_nwse_resize(),
                );
            // 回転の取っ手(枠の上の丸。当たり判定は mouse_down_at 側)
            if self.shape_rot_handle(i).is_some() {
                let mid = (sw + 4.0) / 2.0;
                f = f
                    .child(
                        div()
                            .absolute()
                            .left(px(mid - 1.0))
                            .top(px(-12.0))
                            .w(px(2.0))
                            .h(px(10.0))
                            .bg(chrome.accent),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(mid - 5.0))
                            .top(px(-21.0))
                            .w(px(10.0))
                            .h(px(10.0))
                            .rounded_full()
                            .bg(chrome.primary)
                            .cursor_grab(),
                    );
            }
            Some(f)
        })
        .map(|e| e.into_any_element())
    }

    /// The points of the shape whose points are edited
    pub(crate) fn view_point_marks(&self, chrome: ui::theme::Chrome) -> Vec<gpui::AnyElement> {
        match self.point_edit {
            None => Vec::new(),
            Some(i) => {
                let hs = self.point_handles(i);
                // 頂点と制御点を結ぶ細い線(どの点の取っ手か分かるように)
                let vtx: std::collections::HashMap<usize, (f32, f32)> = hs
                    .iter()
                    .filter(|(_, k, _, _)| *k == PtHandle::Vertex)
                    .map(|(n, _, x, y)| (*n, (*x, *y)))
                    .collect();
                let mut out: Vec<gpui::AnyElement> = Vec::new();
                for (n, kind, hx, hy) in &hs {
                    if *kind != PtHandle::Vertex {
                        if let Some((vx, vy)) = vtx.get(n) {
                            // 斜めの線は div では引けないので、細い箱を
                            // 中点に置いて向きを示す(印であって線ではない)
                            out.push(
                                div()
                                    .absolute()
                                    .left(px((vx + hx) / 2.0 - 1.0))
                                    .top(px((vy + hy) / 2.0 - 1.0))
                                    .w(px(2.0))
                                    .h(px(2.0))
                                    .bg(chrome.accent)
                                    .into_any_element(),
                            );
                        }
                    }
                    let d = match kind {
                        // 頂点は四角、制御点は丸(Illustrator と同じ見分け)
                        PtHandle::Vertex => div()
                            .absolute()
                            .left(px(hx - 4.0))
                            .top(px(hy - 4.0))
                            .w(px(8.0))
                            .h(px(8.0))
                            .bg(gpui::white())
                            .border_2()
                            .border_color(chrome.accent)
                            .cursor_grab(),
                        _ => div()
                            .absolute()
                            .left(px(hx - 3.0))
                            .top(px(hy - 3.0))
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(chrome.primary)
                            .cursor_grab(),
                    };
                    out.push(d.into_any_element());
                }
                out
            }
        }
    }

    /// The frames of the other selected shapes
    pub(crate) fn view_shape_frames_more(&self, chrome: ui::theme::Chrome) -> Vec<gpui::Div> {
        self
            .shape_multi
            .iter()
            .filter_map(|&i| {
                let sp = self.sheet().shapes_new.get(i)?;
                let (x, y, sw, sh) = self.shape_rect(sp)?;
                Some(
                    div()
                        .absolute()
                        .left(px(x - 2.0))
                        .top(px(y - 2.0))
                        .w(px(sw + 4.0))
                        .h(px(sh + 4.0))
                        .border_1()
                        .border_dashed()
                        .border_color(chrome.primary),
                )
            })
            .collect()
    }

    /// The lines of frozen panes
    pub(crate) fn view_freeze_shadow(&self, us: f32) -> Vec<gpui::AnyElement> {
        {
            let mut bands = Vec::new();
            // 分割の仕切り。固定の線より太い灰色の帯にして、**動かせる境目**と
            // 留まっている境目を見分けられるようにする
            {
                let (top, left, _) = self.split_edge();
                let divider = rgb(0x9AA5AE);
                if let Some(y) = top {
                    bands.push(div().absolute().left(px(0.0)).top(px(y - 2.0))
                        .w_full().h(px(4.0)).bg(divider).into_any_element());
                }
                if let Some(x) = left {
                    bands.push(div().absolute().left(px(x - 2.0)).top(px(0.0))
                        .w(px(4.0)).h_full().bg(divider).into_any_element());
                }
            }
            if let Some(f) = self.frozen {
                let c0 = self.visible_cols().first().copied().unwrap_or(0);
                let r0 = self.visible_rows().first().copied().unwrap_or(0);
                // Euro-Office: a 1 px grey line on the edge and, with the shadow on (its default,
                // Main.js sse-freeze-shadow), a soft shadow of about 8 px fading away from it.
                // The horizontal line stops at the vertical scroll bar.
                let line = rgb(0x818181);
                let shadow = |angle: f32| {
                    let from: gpui::Hsla = gpui::rgba(0x00000021).into();
                    let to: gpui::Hsla = gpui::rgba(0x00000000).into();
                    gpui::linear_gradient(angle, gpui::linear_color_stop(from, 0.0), gpui::linear_color_stop(to, 1.0))
                };
                let (ext_r, _) = self.sheet().extent();
                let fit_r = self.rows_snug();
                let v_bar = ui::scrollbar::Metrics {
                    content: (ext_r.max(self.view.row + fit_r) + 1) as f32,
                    view: fit_r as f32, offset: self.view.row as f32, step: 1.0,
                }.scrolls();
                let bar_w = if v_bar && self.part.is_none() { us * ui::scrollbar::THICKNESS } else { 0.0 };
                if f.row > 0 {
                    if let Some((_, _, _, y1)) =
                        self.range_px(Pos::new(f.row - 1, c0), Pos::new(f.row - 1, c0))
                    {
                        if self.freeze_shadow {
                            bands.push(div().absolute().left(px(0.0)).right(px(bar_w)).top(px(y1))
                                .h(px(8.0)).bg(shadow(180.0))
                                .into_any_element());
                        }
                        bands.push(div().absolute().left(px(0.0)).right(px(bar_w)).top(px(y1 - 1.0))
                            .h(px(1.0)).bg(line)
                            .into_any_element());
                    }
                }
                if f.col > 0 {
                    if let Some((_, _, x1, _)) =
                        self.range_px(Pos::new(r0, f.col - 1), Pos::new(r0, f.col - 1))
                    {
                        if self.freeze_shadow {
                            bands.push(div().absolute().left(px(x1)).top(px(0.0)).bottom(px(0.0))
                                .w(px(8.0)).bg(shadow(90.0))
                                .into_any_element());
                        }
                        bands.push(div().absolute().left(px(x1 - 1.0)).top(px(0.0)).bottom(px(0.0))
                            .w(px(1.0)).bg(line)
                            .into_any_element());
                    }
                }
            }
            bands
        }
    }

    /// The fill handle, and the range it is dragged over
    pub(crate) fn view_fill_handle_overlay(&self, chrome: ui::theme::Chrome) -> Vec<gpui::AnyElement> {
        {
            let mut out = Vec::new();
            if self.tool.is_none() && self.macro_dlg.is_none() && !self.object_selected() {
                let (fa, fb) = self.fill_corner();
                if let Some((_, _, x1, y1)) = self.range_px(fa, fb) {
                    out.push(
                        div().absolute()
                            .left(px(x1 - 4.0)).top(px(y1 - 4.0))
                            .w(px(7.0)).h(px(7.0))
                            .bg(chrome.accent)
                            .border_1().border_color(gpui::white())
                            .into_any_element(),
                    );
                }
                if let Some((a, _, to, _)) = self.fill_drag {
                    if let Some((x0, y0, x1, y1)) = self.range_px(a, to) {
                        out.push(
                            div().absolute()
                                .left(px(x0)).top(px(y0))
                                .w(px(x1 - x0)).h(px(y1 - y0))
                                .border_2().border_color(chrome.accent)
                                .into_any_element(),
                        );
                    }
                }
            }
            out
        }
    }

    /// The picture of a sparkline for a cell of `w` by `h` pixels
    pub(crate) fn sparkline(&self, s: &book::sparkline::Sparkline, w: f32, h: f32) -> gpui::Img {
        use std::hash::{Hash, Hasher};
        // Pixels for a point of the cell at full size
        let k = self.zoom * 96.0 / 72.0;
        let svg = s.svg(w / k, h / k, k);
        let mut key = std::collections::hash_map::DefaultHasher::new();
        ("sparkline", &svg).hash(&mut key);
        let picture = || std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg, svg.into_bytes()));
        let src = self.img_cache.borrow_mut().entry(key.finish() as usize).or_insert_with(picture).clone();
        gpui::img(src).absolute().left(px(0.0)).top(px(0.0)).w(px(w)).h(px(h))
    }

    /// The merged cells, drawn over the grid
    pub(crate) fn view_merge_overlays(&self, chrome: ui::theme::Chrome, window: &Window) -> Vec<gpui::AnyElement> {
        {
            let mut out = Vec::new();
            let merges = self.sheet().merges.clone();
            let on_merge = |r: &book::CondRule| {
                let (from, to) = r.range;
                merges.iter().any(|(a, _)| (from.row..=to.row).contains(&a.row) && (from.col..=to.col).contains(&a.col))
            };
            let cond = self.book.cond_ready(self.active, &on_merge);
            let sparklines = self.book.sparklines(self.active);
            for (a, b) in merges {
                let rect = self.range_px(a, b);
                if std::env::var_os("JO_MERGE_LOG").is_some() {
                    eprintln!("merge {}:{} rect={rect:?}", a.a1(), b.a1());
                }
                let Some((x0, y0, x1, y1)) = rect else { continue };
                let cell_hold = self.shown_cell(a);
                let cell = cell_hold.as_deref();
                let mut f = cell.map(|x| x.fmt.clone()).unwrap_or_default();
                book::table_style::dress(self.sheet(), &self.book.theme, &|n| self.book.cell_style(n), a, &mut f);
                let v = cell.map(|x| x.value.clone()).unwrap_or(Value::Empty);
                let ck = typeset::look::resolve_cond(&cond, a, &v);
                ck.dress(&mut f);
                let mut shown = book::format_value(&v, f.number_format.as_deref(), self.book.date1904);
                if let Some(c) = book::format_color(&v, f.number_format.as_deref()) {
                    f.color = Some(c.into());
                }
                if self.sheet().hides_zero(&v) || ck.hide_value {
                    shown.clear();
                }
                // 結合の上で編集中は、打ちかけを結合の枠の中に見せる(セルと同じ)
                // (not while it is only selected: it shows its value until editing starts)
                if self.cursor == a && (self.editing() || self.edit_armed) {
                    shown = String::new(); // the editor box draws it
                }
                // 下地: 塗り > 白。選択に入っていれば緑を混ぜる(セルと同じ)
                let mut base = f.fill.as_deref().map(hex).unwrap_or(gpui::Rgba {
                    r: 1.0, g: 1.0, b: 1.0, a: 1.0,
                });
                let sel_on = self.anchor.is_some() && !self.object_selected() && {
                    let (sa, sb) = self.sel_rect();
                    sa.row <= a.row && b.row <= sb.row && sa.col <= a.col && b.col <= sb.col
                };
                if sel_on && Some(a) != Some(self.active_cell()) {
                    base = tint(base, 0.20);
                }
                // The merged area takes its top-left cell's fill, gradients and
                // patterns included, as a single cell does (`cell_background`);
                // before 2026-10-15 only a solid fill was drawn here
                let (bgv, pat) = cell_background(&f, base);
                let mut d = div().absolute()
                    .left(px(x0)).top(px(y0))
                    .w(px((x1 - x0).max(2.0))).h(px((y1 - y0).max(2.0)))
                    .bg(bgv)
                    .px(px(2.0 * self.zoom)).flex().overflow_hidden()
                    .font_family(self.font_name.clone())
                    .text_size(px(cell_font_px(f.size_c, self.zoom)))
                    .line_height(px(self.row_line_px(&f, y1 - y0)));
                if let Some(pt) = pat {
                    // A pattern lies over the fill and under the text
                    d = d.child(div().absolute().inset_0().bg(pt));
                }
                if let Some(s) = sparklines.iter().find(|s| s.at == a) {
                    d = d.child(self.sparkline(s, x1 - x0, y1 - y0));
                }
                match f.valign {
                    book::VAlign::Top => d = d.items_start(),
                    book::VAlign::Middle => d = d.items_center(),
                    book::VAlign::Bottom => d = d.items_end().pb(px(self.zoom)),
                    book::VAlign::Distribute => d = d.items_start(),
                }
                // A moment with a zone is a date and time: right-aligned like a
                // number, and never read as markdown (Los_Angeles has a `_`)
                let is_num = matches!(v, Value::Number(_) | Value::Zoned { .. });
                d = match f.align {
                    HAlign::Left => d.justify_start(),
                    HAlign::Center => d.justify_center(),
                    HAlign::Right => d.justify_end(),
                    HAlign::Justify => d.justify_between(),
                    // セルと同じ扱い(model.rs の断り書きのとおり、
                    // 選択範囲内で中央は今のところただの中央)
                    HAlign::CenterContinuous => d.justify_center(),
                    HAlign::Distribute => d.justify_between(),
                    HAlign::General if is_num => d.justify_end(),
                    HAlign::General => d.justify_start(),
                };
                let mut wrap_w = x1 - x0 - 4.0 * self.zoom;
                if f.indent > 0 {
                    let step = self.indent_px(&f).min(px((wrap_w - 1.0).max(0.0)));
                    d = match f.align {
                        HAlign::Right => d.pr(step),
                        HAlign::Distribute => d.px(step),
                        HAlign::Left => d.pl(step),
                        HAlign::General if !is_num => d.pl(step),
                        _ => d,
                    };
                    if matches!(f.align, HAlign::Right | HAlign::Left) || f.align == HAlign::General && !is_num {
                        wrap_w -= f32::from(step);
                    }
                }
                if f.bold { d = d.font_weight(gpui::FontWeight::BOLD); }
                if f.italic { d = d.italic(); }
                if f.underline { d = d.underline(); }
                if f.strike { d = d.line_through(); }
                // A font with no colour is automatic (ECMA-376 18.8.22): black, as in a single cell
                d = d.text_color(f.color.as_deref().map(hex).unwrap_or(AUTO_CELL_TEXT));
                if let Some(name) = self.eff_font(&f) {
                    d = self.in_face(d, &name);
                }
                // カーソルが結合の上なら選択の枠(セルと同じ緑)
                if self.cursor == a && self.anchor.is_none() && !self.object_selected() {
                    d = d.border_2().border_color(chrome.accent);
                } else {
                    // The borders lie on the outline. No `relative()` here: it would undo the
                    // place of this absolute box
                    // The right and bottom edge of a merged cell are those of the cells on that
                    // side (a border laid on the outline sits on them, not on the top-left cell)
                    let mut bs = f.borders;
                    let edge_of = |p: Pos| self.sheet().get(p).map(|c| c.fmt.borders);
                    for p in [Pos::new(a.row, b.col), b] {
                        if let Some(e) = edge_of(p).filter(|e| e.right.on) {
                            bs.right = e.right;
                            break;
                        }
                    }
                    for p in [Pos::new(b.row, a.col), b] {
                        if let Some(e) = edge_of(p).filter(|e| e.bottom.on) {
                            bs.bottom = e.bottom;
                            break;
                        }
                    }
                    let bs = &bs;
                    let bar = |horiz: bool, start: bool, e: book::Edge| {
                        let b = crate::view::edge_line(e, horiz);
                        match (horiz, start) {
                            (true, true) | (false, true) => b.left(px(0.0)).top(px(0.0)),
                            (true, false) => b.left(px(0.0)).bottom(px(0.0)),
                            (false, false) => b.top(px(0.0)).right(px(0.0)),
                        }
                    };
                    let mut kids: Vec<gpui::AnyElement> = Vec::new();
                    if bs.top.on { kids.push(bar(true, true, bs.top).into_any_element()); }
                    if bs.bottom.on { kids.push(bar(true, false, bs.bottom).into_any_element()); }
                    if bs.left.on { kids.push(bar(false, true, bs.left).into_any_element()); }
                    if bs.right.on { kids.push(bar(false, false, bs.right).into_any_element()); }
                    d = d.children(kids);
                }
                if f.rotation == Some(255) {
                    let kids = self.vertical_block(&f, &shown, x1 - x0, y1 - y0);
                    out.push(d.children(kids).into_any_element());
                } else if let Some(deg) = book::turned::angle(f.rotation).filter(|_| !shown.is_empty()) {
                    let (w, h) = (x1 - x0, y1 - y0);
                    let kids = match self.rot_image(window, &f, &shown, w, h, deg, f.align == HAlign::General && is_num) {
                        Some(img) => vec![img],
                        None => self.rot_block(window, &f, &shown, h, deg),
                    };
                    out.push(d.children(kids).into_any_element());
                } else if matches!(f.align, HAlign::Distribute | HAlign::Justify) && !shown.is_empty() {
                    let blk = self.spread_block(window, &f, f.italic, &shown, x1 - x0 - 4.0 * self.zoom, y1 - y0);
                    out.push(d.justify_start().child(blk).into_any_element());
                } else if f.wrap && !shown.is_empty() {
                    // Broken and stepped as on paper, as in a single cell
                    let runs = self.sheet().rich_runs.get(&a).map_or(&[][..], |rs| &rs[..]);
                    let same = runs.iter().map(|r| r.text.as_str()).collect::<String>() == shown;
                    let blk = self.wrap_block(window, &f, f.italic, &shown, if same { runs } else { &[] }, wrap_w, is_num);
                    out.push(d.justify_start().child(blk).into_any_element());
                } else if let Some(s) = book::format_spaced(&v, f.number_format.as_deref(), self.book.date1904).filter(|s| is_num && s.joined() == shown) {
                    out.push(d.child(crate::view_grid::spaced_text(&s, f.italic, self.draw_face(self.eff_font(&f).as_deref()).as_deref())).into_any_element());
                } else {
                    out.push(d.child(self.one_line_body(a, shown, f.italic, self.eff_font(&f).as_deref())).into_any_element());
                }
            }
            out
        }
    }

    /// The frames of the pivot tables
    pub(crate) fn view_pivot_frames(&self, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        {
            let name = &self.book.sheets[self.active].name;
            let mut out = Vec::new();
            for (pi, d) in self.book.pivots.iter().enumerate() {
                if d.sheet != *name || d.size.0 == 0 {
                    continue;
                }
                let a = d.dest;
                let b = Pos::new(a.row + d.size.0 - 1, a.col + d.size.1 - 1);
                let Some((x0, y0, x1, y1)) = self.range_px(a, b) else { continue };
                let inside = self.pivot_at(self.cursor).is_some()
                    && self.cursor.row >= a.row && self.cursor.row <= b.row
                    && self.cursor.col >= a.col && self.cursor.col <= b.col;
                // No label is drawn; the owner decided on 2026-08-07 that it covers the
                // cell contents and gets in the way. A heavy border, the purple tab and
                // the note in the status bar are enough
                let mut f = div().absolute()
                    .left(px(x0)).top(px(y0))
                    .w(px((x1 - x0).max(2.0))).h(px((y1 - y0).max(2.0)))
                    .border_color(rgb(0x8A63C9)).rounded_sm();
                f = if inside { f.border_2() } else { f.border_1() };
                out.push(f.into_any_element());
                // 見出しの ▼(ピボット内の絞り込み)。Excel と同じく、
                // 1行目の札(合計 / 金額・月)がある形では、月の札に列の ▼、
                // 見出し行の行の欄に行の ▼ を置く
                let mut spots: Vec<(Pos, String)> = Vec::new();
                for (col, row, field) in crate::py::pivot_heads(d) {
                    if col < d.size.1 && row < d.size.0 {
                        spots.push((Pos::new(a.row + row, a.col + col), field));
                    }
                }
                for (hp, field) in spots {
                    let Some((hx0, hy0, hx1, hy1)) = self.range_px(hp, hp) else { continue };
                    if hx1 - hx0 < 30.0 {
                        continue; // 細すぎる列には出さない(文字に被る)
                    }
                    let hidden: std::collections::BTreeSet<String> = self
                        .book
                        .pivots[pi]
                        .hide
                        .iter()
                        .find(|(f, _)| *f == field)
                        .map(|(_, vs)| vs.iter().cloned().collect())
                        .unwrap_or_default();
                    let active = !hidden.is_empty();
                    out.push(
                        div().id(SharedString::from(format!("pflt{pi}-{}-{}", hp.row, hp.col)))
                            .absolute()
                            .left(px(hx1 - 15.0))
                            .top(px(hy0 + ((hy1 - hy0) - 13.0).max(0.0) / 2.0))
                            .w(px(13.0)).h(px(13.0)).rounded_sm()
                            .flex().items_center().justify_center()
                            .bg(if active { rgb(0xFFFFFF) } else { rgb(0x5C86D6) })
                            .text_color(if active { chrome.accent } else { chrome.toolbar })
                            .text_size(px(9.0))
                            .cursor_pointer()
                            .child("▼")
                            .on_mouse_down(gpui::MouseButton::Left, {
                                let field = field.clone();
                                let hidden = hidden.clone();
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.anchor = None;
                                    this.cursor = hp;
                                    this.sync_input();
                                    this.pivot_flt =
                                        Some((pi, field.clone(), hidden.clone()));
                                    this.pivot_filter_pick();
                                    cx.notify();
                                })
                            })
                            .into_any_element(),
                    );
                }
            }
            out
        }
    }

    /// The dashed frame of the copied range
    pub(crate) fn view_ants(&self, chrome: ui::theme::Chrome) -> Option<gpui::AnyElement> {
        self.clip_range.and_then(|(si, a, b)| {
            if si != self.active {
                return None;
            }
            self.range_px(a, b).map(|(x0, y0, x1, y1)| {
                div().absolute()
                    .left(px(x0)).top(px(y0))
                    .w(px((x1 - x0).max(2.0))).h(px((y1 - y0).max(2.0)))
                    .border_2().border_dashed().border_color(chrome.accent)
            })
        })
        .map(|e| e.into_any_element())
    }
}

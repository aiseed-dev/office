//! The galleries behind the bullet, numbering and multilevel list buttons, as Euro-Office draws
//! them (`DE.Views.Toolbar`: a `DataView` of tiles under a title, the tile of the current list
//! outlined), and the table of contents gallery of the References tab. The presets are in
//! `typeset::list_preset` (the library of Euro-Office); this file draws their tiles and applies
//! the one that is picked.

use crate::*;
use typeset::{ListKind, ParaStyle, PresetKind};

/// Bullet tiles are 42 px square, the other tiles 82 px; 6 px lie between tiles and 12 px
/// between the panel's edge and the tiles
const BULLET_TILE: f32 = 42.0;
const LIST_TILE: f32 = 82.0;
const GAP: f32 = 6.0;
const PAD: f32 = 12.0;
/// The line under a mark in a tile and the border of a tile (Euro-Office's `#c0c0c0`, `#e1e1e1`)
const LINE: u32 = 0xC0C0C0;
const TILE_BORDER: u32 = 0xE1E1E1;
/// The outline of the tile of the current list
const TILE_ON: u32 = 0x4473CA;

impl Writer {
    /// The gallery a split button's list is: the kind of presets, how many tiles stand in a row
    fn gallery_shape(kind: &str) -> Option<(PresetKind, usize, f32)> {
        match kind {
            "sp-markers" => Some((PresetKind::Bullet, 3, BULLET_TILE)),
            "sp-numbering" => Some((PresetKind::Number, 4, LIST_TILE)),
            "sp-multilevels" => Some((PresetKind::Multi, 4, LIST_TILE)),
            _ => None,
        }
    }

    /// The tiles of a gallery as list entries (the key is the id of the preset, `0` for "none"),
    /// which the arrow keys and Enter walk through
    pub(crate) fn gallery_items(kind: &str) -> Vec<(String, String)> {
        let Some((pk, _, _)) = Self::gallery_shape(kind) else { return Vec::new() };
        std::iter::once(("0".to_string(), ui::t!("none").to_string()))
            .chain(typeset::presets_of(pk).map(|p| (p.id.to_string(), Self::gallery_tip(p))))
            .collect()
    }

    /// The tooltip of a tile: Euro-Office names the bullets only
    fn gallery_tip(p: &typeset::ListPreset) -> String {
        if p.kind != PresetKind::Bullet {
            return String::new();
        }
        match p.id {
            1 => ui::t!("tip_markers_round"),
            2 => ui::t!("tip_markers_hollow_round"),
            3 => ui::t!("tip_markers_square"),
            4 => ui::t!("tip_markers_star"),
            5 => ui::t!("tip_markers_arrow"),
            6 => ui::t!("tip_markers_check"),
            7 => ui::t!("tip_markers_rhombus"),
            _ => ui::t!("tip_markers_dash"),
        }
        .to_string()
    }

    /// The tile to outline: the preset of the list the cursor is in when it belongs to this
    /// gallery, "none" (0) when the cursor is in no list, nothing when it is in a list of
    /// another gallery
    pub(crate) fn gallery_current(&self, pk: PresetKind) -> Option<u8> {
        let p = self.rp_para()?;
        if p.list == ListKind::None {
            return Some(0);
        }
        p.list_preset_id().filter(|id| typeset::preset(*id).is_some_and(|q| q.kind == pk))
    }

    /// The title above the tiles
    fn gallery_title(kind: &str) -> String {
        match kind {
            "sp-markers" => ui::t!("list_bullet_library"),
            "sp-numbering" => ui::t!("list_number_library"),
            _ => ui::t!("list_multilevel_library"),
        }
        .to_string()
    }

    /// The lines a tile shows: for each of three rows its level, the mark, and a note (the
    /// heading a level is tied to)
    fn gallery_rows(p: &typeset::ListPreset) -> Vec<(usize, String, Option<String>)> {
        (0..3)
            .map(|row| {
                // A one-level preset shows its first three numbers, a multilevel one its first
                // three levels
                let multi = p.kind == PresetKind::Multi;
                let (level, counters) = if multi { (row, vec![1, 1, 1]) } else { (0, vec![row + 1]) };
                let mark = p.mark(&counters, level).unwrap_or_default().replace('\u{25b6}', "\u{27a2}");
                let note = p.headings.then(|| {
                    let base = ui::t!("heading_1");
                    format!("{} {}", base.trim_end_matches('1').trim_end(), row + 1)
                });
                (if multi { row } else { 0 }, mark, note)
            })
            .collect()
    }

    /// The panel under a list button: the title, the tiles in rows
    pub(crate) fn list_gallery_panel(&self, kind: &'static str, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let us = self.ui_scale;
        let c = ui::theme::chrome(self.dark, ui::theme::App::Doc);
        let (pk, cols, tile) = Self::gallery_shape(kind).unwrap_or((PresetKind::Bullet, 3, BULLET_TILE));
        let btn = kind.strip_prefix("sp-").unwrap_or(kind);
        let (bx, by, _bw, bh) = self.btn_box.borrow().get(btn).copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let ids: Vec<u8> = std::iter::once(0).chain(typeset::presets_of(pk).map(|p| p.id)).collect();
        let now = self.gallery_current(pk);
        let width = cols as f32 * tile + (cols as f32 - 1.0) * GAP + 2.0 * PAD;
        let rows = ids.len().div_ceil(cols);
        let want_h = rows as f32 * (tile + GAP) + 2.0 * PAD + 20.0;
        let (up, at, max_h) = ui::combo::pop_place(by, by + bh, want_h * us, self.room().1);
        let x = ui::combo::pop_x_w(bx - 3.0, self.room().0, width * us);
        let mut grid = div().flex().flex_row().flex_wrap().gap(px(us * GAP)).w(px(us * (width - 2.0 * PAD)));
        for id in ids {
            let on = Some(id) == now;
            let hover = c.hover;
            let label = typeset::preset(id).map(Self::gallery_tip).unwrap_or_default();
            let mut t = div()
                .id(SharedString::from(format!("{kind}-tile-{id}")))
                .w(px(us * tile)).h(px(us * tile)).flex_none().overflow_hidden()
                .rounded(px(us * 3.0)).bg(gpui::white()).cursor_pointer()
                .border_color(crate::dk::lc(if on { TILE_ON } else { TILE_BORDER }))
                .when(on, |d| d.border_2()).when(!on, |d| d.border_1())
                .hover(move |s| s.bg(hover))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
                    cx.stop_propagation();
                    t.choose_list(kind, &id.to_string(), cx);
                    cx.notify();
                }));
            if !label.is_empty() {
                t = t.tooltip(move |_, cx| cx.new(|_| crate::view::Tip(label.clone().into(), us)).into());
            }
            t = match typeset::preset(id) {
                None => t.flex().items_center().justify_center().text_size(px(us * if pk == PresetKind::Bullet { 11.0 } else { 14.0 }))
                    .text_color(crate::dk::lc(0x333333)).child(ui::t!("none")),
                Some(p) if p.kind == PresetKind::Bullet => {
                    // The arrow head is held as U+25B6; Euro-Office's tile draws Wingdings' arrow, U+27A2
                    let glyph = if p.levels[0].text == "\u{25b6}" { "\u{27a2}" } else { p.levels[0].text };
                    // Euro-Office draws "o" and the dash a little larger than the squares
                    let size = match glyph {
                        "\u{2022}" | "\u{25aa}" | "\u{2013}" => 40.0,
                        "\u{27a2}" | "\u{2713}" => 36.0,
                        _ => 30.0,
                    };
                    t.flex().items_center().justify_center().text_size(px(us * size)).text_color(gpui::black()).child(glyph)
                }
                Some(p) => {
                    let mut col = div().flex().flex_col().pt(px(us * 8.0)).pl(px(us * 8.0)).pr(px(us * 6.0));
                    for (lv, mark, note) in Self::gallery_rows(p) {
                        let mut row = div().h(px(us * 21.0)).flex().flex_row().items_center().gap(px(us * 5.0)).overflow_hidden()
                            .pl(px(us * 7.0 * lv as f32)).text_size(px(us * 15.0)).text_color(gpui::black())
                            .child(div().flex_none().whitespace_nowrap().child(SharedString::from(mark)));
                        if let Some(n) = note {
                            row = row.child(div().flex_none().whitespace_nowrap().text_size(px(us * 11.0)).text_color(crate::dk::lc(0x888888)).child(SharedString::from(n)));
                        }
                        row = row.child(div().flex_1().min_w(px(8.0 * us)).h(px(us * 2.0)).bg(crate::dk::lc(LINE)));
                        col = col.child(row);
                    }
                    t.child(col)
                }
            };
            grid = grid.child(t);
        }
        let panel = div().id("list-gallery").absolute().left(px(x)).w(px(us * width)).max_h(px(max_h)).overflow_y_scroll().occlude()
            .p(px(us * PAD)).pt(px(us * 8.0)).flex().flex_col().gap(px(us * 6.0))
            .rounded(px(us * 8.0)).bg(gpui::white()).border_1().border_color(c.border).shadow_md()
            .text_size(px(us * 12.0)).text_color(crate::dk::lc(0x444444))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().h(px(us * 18.0)).flex().items_center().child(SharedString::from(Self::gallery_title(kind))))
            .child(grid);
        if up { panel.bottom(px(at)) } else { panel.top(px(at)) }
    }

    /// The panel under the Table of Contents button: Euro-Office's two styles as tiles (the
    /// entries with a dot leader and the page number; the entries as links) and the entry that
    /// takes the table away
    pub(crate) fn toc_gallery_panel(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let us = self.ui_scale;
        let c = ui::theme::chrome(self.dark, ui::theme::App::Doc);
        let (bx, by, _bw, bh) = self.btn_box.borrow().get("toc").copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let width = 272.0;
        let (up, at, max_h) = ui::combo::pop_place(by, by + bh, 290.0 * us, self.room().1);
        let x = ui::combo::pop_x_w(bx - 3.0, self.room().0, width * us);
        let has = self.doc.paragraphs().any(|p| matches!(p.style, ParaStyle::Toc(_)));
        let mut panel = div().id("toc-gallery").absolute().left(px(x)).w(px(us * width)).max_h(px(max_h)).overflow_y_scroll().occlude()
            .p(px(us * 12.0)).flex().flex_col().gap(px(us * 6.0))
            .rounded(px(us * 8.0)).bg(gpui::white()).border_1().border_color(c.border).shadow_md()
            .text_size(px(us * 12.0)).text_color(crate::dk::lc(0x444444))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for style in ["1", "2"] {
            let links = style == "2";
            let base = ui::t!("heading_1").trim_end_matches('1').trim_end().to_string();
            let h = |n: usize| format!("{base} {n}");
            let line = |text: &str, level: usize, page: Option<&'static str>| {
                let mut r = div().h(px(us * 16.0)).flex().flex_row().items_center().pl(px(us * 12.0 * level as f32)).text_size(px(us * 11.0))
                    .child(div().flex_none().whitespace_nowrap().text_color(crate::dk::lc(if links { 0x0000FF } else { 0x000000 }))
                        .when(links, |d| d.underline()).child(SharedString::from(text.to_string())));
                if let Some(pg) = page {
                    r = r.child(div().flex_1().min_w(px(8.0)).mx(px(us * 2.0)).border_b_1().border_dashed().border_color(crate::dk::lc(0x888888)))
                        .child(div().flex_none().text_color(gpui::black()).child(pg));
                }
                r
            };
            let tile = div().id(SharedString::from(format!("toc-tile-{style}"))).h(px(us * 82.0)).w_full().flex_none().overflow_hidden()
                .rounded(px(us * 3.0)).bg(gpui::white()).cursor_pointer().border_1().border_color(crate::dk::lc(TILE_BORDER))
                .px(px(us * 10.0)).py(px(us * 10.0)).flex().flex_col().gap(px(us * 2.0))
                .hover(|s| s.border_color(crate::dk::lc(TILE_ON)))
                .child(line(&h(1), 0, (!links).then_some("1")))
                .child(line(&h(2), 1, (!links).then_some("1")))
                .child(line(&h(3), 2, (!links).then_some("2")))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
                    cx.stop_propagation();
                    t.choose_list("toc", style, cx);
                    cx.notify();
                }));
            panel = panel.child(tile);
        }
        let hover = c.hover;
        panel = panel.child(
            div().id("toc-remove").h(px(us * 26.0)).flex().items_center().px(px(us * 6.0)).rounded(px(us * 3.0))
                .when(has, |d| d.cursor_pointer().hover(move |s| s.bg(hover))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|t, _, _, cx| {
                        cx.stop_propagation();
                        t.choose_list("toc", "remove", cx);
                        cx.notify();
                    })))
                .when(!has, |d| d.opacity(0.45))
                .child(ui::t!("toc_remove").to_string()),
        );
        if up { panel.bottom(px(at)) } else { panel.top(px(at)) }
    }

    /// An entry of the Table of Contents gallery: a style inserts the table (or puts it again in
    /// that style), "remove" takes it away
    pub(crate) fn choose_toc(&mut self, key: &str) {
        match key {
            "remove" => {
                self.remove_toc();
            }
            "2" => self.make_toc_style(true),
            _ => self.make_toc_style(false),
        }
    }

    /// A tile was picked in the gallery of `kind`: apply the preset to the paragraphs of the
    /// selection (`0` takes the list away)
    pub(crate) fn choose_gallery(&mut self, kind: &str, key: &str) {
        let Some((pk, _, _)) = Self::gallery_shape(kind) else { return };
        let id: u8 = key.parse().unwrap_or(0);
        match typeset::preset(id).filter(|p| p.kind == pk) {
            None => self.remove_list(),
            Some(p) => self.apply_list_preset(p),
        }
    }

    /// Take the list away from the paragraphs of the selection, with the indent that the list
    /// gave them
    pub(crate) fn remove_list(&mut self) {
        let lists = self.style_lists();
        self.list_para(move |p| {
            let from_style = p.style_id.as_ref().is_some_and(|i| lists.contains_key(i));
            Self::take_list_off(p, from_style, None);
        });
    }

    /// Make the paragraphs of the selection items of the list a preset gives. A bullet and a
    /// number keep their mark in the paragraph (`list_text`, `list_fmt`, `list_font`), a
    /// multilevel preset is named by the paragraph's `list_id`
    pub(crate) fn apply_list_preset(&mut self, p: &'static typeset::ListPreset) {
        match p.kind {
            PresetKind::Bullet | PresetKind::Number => self.list_para(move |q| {
                clear_list_mark(q);
                set_preset_mark(q, p);
            }),
            PresetKind::Multi | PresetKind::Pasted => {
                let list_id = typeset::preset_list_id(p.id, self.gallery_instance(p.id));
                let set = move |q: &mut typeset::Paragraph| {
                    clear_list_mark(q);
                    q.list_id = Some(list_id);
                    // The indent of the level is the preset's, not the paragraph's own
                    q.left_twips = 0;
                    q.first_line_twips = 0;
                    q.first_line_chars = None;
                    q.indent_explicit = false;
                    q.ind_chars = None;
                    // The levels of a preset that is tied to the headings follow the heading
                    if p.headings {
                        if let ParaStyle::Heading(n) = q.style {
                            q.indent = (n.saturating_sub(1)).min(8);
                        }
                    }
                    let shown = p.level((q.indent as usize).min(8));
                    q.list = if shown.text.contains('%') || shown.text.is_empty() { ListKind::Number } else { ListKind::Bullet };
                };
                self.para(set);
                // Euro-Office ties such a preset to the heading styles: every heading of the
                // document takes part, not only the selection
                if p.headings {
                    for q in self.doc.paragraphs_mut() {
                        if matches!(q.style, ParaStyle::Heading(_)) {
                            set(q);
                        }
                    }
                    self.relayout_keep();
                }
            }
        }
    }

    /// The instance of preset `id` the paragraphs of the selection join: the list just above them
    /// goes on when it is the same preset, else a new list starts (the numbers start again at 1)
    fn gallery_instance(&mut self, id: u8) -> u32 {
        if self.target == Target::Body {
            self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        }
        let first = self.doc.para_range(self.ed.selection()).start;
        let above = first.checked_sub(1).and_then(|i| self.doc.paragraphs().nth(i));
        if let Some((pr, inst)) = above.and_then(|q| q.list_id).and_then(typeset::preset_of_list_id) {
            if pr.id == id && self.target == Target::Body {
                return inst;
            }
        }
        self.next_preset_instance()
    }

    /// An instance no preset list of the document has
    pub(crate) fn next_preset_instance(&self) -> u32 {
        let mut last = 0;
        typeset::each_paragraph(&self.doc.blocks, &mut |p| {
            last = p.list_id.and_then(typeset::preset_of_list_id).map_or(last, |(_, i)| last.max(i));
        });
        last + 1
    }
}

/// Forget the mark a paragraph had, so that the one a preset gives is not mixed with it
pub(crate) fn clear_list_mark(p: &mut typeset::Paragraph) {
    p.list_text = None;
    p.list_fmt = None;
    p.list_id = None;
    p.list_level = None;
    p.list_font = None;
    p.list_color = None;
    p.list_size_pt = None;
    p.list_bold = false;
    p.list_jc = 0.0;
    p.list_gap_pt = 0.0;
    p.list_no_tab = false;
    p.list_off = false;
}

/// Give a paragraph the mark of a bullet or number preset (the kind, the text, the format and the
/// face of its first level)
pub(crate) fn set_preset_mark(q: &mut typeset::Paragraph, p: &typeset::ListPreset) {
    // A paragraph that becomes an item gives up its own indents, as in Euro-Office
    // (`Paragraph.ApplyNumPr`)
    if q.list == ListKind::None {
        (q.left_twips, q.first_line_twips, q.first_line_chars, q.indent_explicit) = (0, 0, None, false);
        q.ind_chars = None;
        // The first level: the steps of a plain paragraph are an indent, not a level
        q.indent = 0;
    }
    let l = p.level(0);
    match p.kind {
        PresetKind::Bullet => {
            q.list = ListKind::Bullet;
            q.list_text = Some(l.text.to_string());
            q.list_font = l.screen_font().map(str::to_string);
        }
        _ => {
            q.list = ListKind::Number;
            q.list_fmt = Some(l.fmt);
            q.list_text = Some(l.text.to_string());
        }
    }
}

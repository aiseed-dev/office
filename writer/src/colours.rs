//! The colour palette of the document editor: Euro-Office's grid (theme colours with their
//! tints, standard colours, recent colours) for the font colour, highlight, shading and the
//! colour buttons of the right panel, and the "More colors" window.

use crate::*;
use crate::rpanel::Look;
use ui::colordlg::Hsb;

impl Writer {
    /// The words of the palette
    fn pal_labels() -> ui::palette::Labels {
        ui::palette::Labels {
            theme: ui::t!("pal_theme_colours").into(),
            standard: ui::t!("pal_standard_colours").into(),
            recent: ui::t!("pal_recent_colours").into(),
            more: ui::t!("pal_more_colours").into(),
        }
    }

    /// The ten theme colours of the open document in Euro-Office's order (background 1, text 1,
    /// background 2, text 2, accent 1 to 6), from its theme part. Empty when the document has
    /// none, so that the palette shows the Office theme.
    pub(crate) fn pal_theme(&self) -> Vec<String> {
        let t = &self.doc.theme_colors;
        if t.len() < 10 {
            return Vec::new();
        }
        let hex = |i: usize| t[i].trim_start_matches('#').to_uppercase();
        // The theme part's order is dk1, lt1, dk2, lt2, accent1 to accent6
        vec![hex(1), hex(0), hex(3), hex(2), hex(4), hex(5), hex(6), hex(7), hex(8), hex(9)]
    }

    /// The first row and the colour that is on now, for the colour list `kind`
    fn pal_top(&self, kind: &str) -> (ui::palette::Spec<'static>, Option<String>) {
        let f = self.fmt_now();
        let (top, now) = match kind {
            "sp-fontcolor" => ((ui::t!("automatic").into(), Some("000000".to_string())), f.color.clone()),
            "sp-highlight" => ((ui::t!("rp_no_fill").into(), None), f.highlight.clone()),
            "sp-pagecolor" => ((ui::t!("rp_no_fill").into(), None), self.doc.page_color.clone()),
            "sp-bdcolour" => ((ui::t!("automatic").into(), Some("000000".to_string())), self.bd_colour.map(|c| format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]))),
            _ => ((ui::t!("rp_no_fill").into(), None), self.rp_para().and_then(|p| p.shade)),
        };
        let spec = ui::palette::Spec {
            top: Some(top),
            theme: &[],
            recent: &[],
            selected: None,
            extra: &[],
            labels: Self::pal_labels(),
        };
        (spec, now.map(|c| c.trim_start_matches('#').to_uppercase()))
    }

    /// A press on the palette of a ribbon colour list (also what the tests press)
    pub(crate) fn palette_pick(&mut self, kind: &'static str, pick: ui::palette::Pick) {
        self.open_list = None;
        match pick {
            ui::palette::Pick::Top => self.choose_split_list(kind, if matches!(kind, "sp-fontcolor" | "sp-bdcolour") { "auto" } else { "none" }),
            ui::palette::Pick::Color(h) => self.choose_split_list(kind, &h),
            ui::palette::Pick::More => self.open_colour_dlg(kind, None),
            ui::palette::Pick::Extra(_) => {}
        }
    }

    /// The palette that the ribbon's colour buttons open (font colour, highlight, shading)
    pub(crate) fn colour_palette(&self, kind: &'static str, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let c = ui::theme::chrome(self.dark, ui::theme::App::Doc);
        let us = self.ui_scale;
        let btn = kind.strip_prefix("sp-").unwrap_or(kind);
        let btn = if kind == "sp-bdcolour" { "borders" } else { btn };
        let (bx, by, _bw, bh) = self.btn_box.borrow().get(btn).copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let (mut spec, now) = self.pal_top(kind);
        let theme = self.pal_theme();
        spec.theme = &theme;
        spec.recent = &self.recent_colours;
        spec.selected = now.as_deref();
        let w = us * ui::palette::WIDTH;
        let x = bx.min((self.room().0 - w - 8.0).max(0.0));
        let (up, at, _) = ui::combo::pop_place(by, by + bh, us * ui::palette::height(&spec), self.room().1);
        let pal = ui::palette::palette("pick-palette", &spec, &c, us, cx, move |this: &mut Writer, pick, cx| {
            this.palette_pick(kind, pick);
            cx.notify();
        });
        let el = div().id("pick-palette-panel").absolute().left(px(x))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(pal);
        if up { el.bottom(px(at)) } else { el.top(px(at)) }
    }

    /// The colour a colour button applies when its icon is pressed: the last one chosen in its list
    /// (`auto` for the font colour, `none` for no fill), and before any was chosen Euro-Office's first
    /// values: the text colour 1 of the theme, yellow, and the background colour 1 of the theme
    pub(crate) fn last_colour_of(&self, kind: &'static str) -> String {
        if let Some(c) = self.last_colour.get(kind) {
            return c.clone();
        }
        let theme = self.pal_theme();
        match kind {
            "sp-fontcolor" => theme.get(1).cloned().unwrap_or_else(|| "000000".into()),
            "sp-highlight" => "FFFF00".into(),
            _ => theme.first().cloned().unwrap_or_else(|| "FFFFFF".into()),
        }
    }

    /// The highlight pen takes the selection that was just made: the colour that is on already is
    /// taken off again, any other colour is put on (Euro-Office, `Document_Format_Paste` of a marker)
    pub(crate) fn pen_apply(&mut self) {
        let Some(key) = self.pen.clone() else { return };
        if !self.has_fmt_selection() {
            return;
        }
        let want = typeset::highlight_name(&key).map(str::to_string);
        let same = want.is_some() && self.fmt_now().highlight.as_deref().and_then(typeset::highlight_name) == want.as_deref();
        let v = if same { None } else { want };
        self.toggle(move |f| f.highlight = v.clone());
    }

    /// The panel under the Highlight Color arrow: Euro-Office's 16 colours in four columns, and
    /// the entry for no fill under a line
    pub(crate) fn highlight_palette(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let c = ui::theme::chrome(self.dark, ui::theme::App::Doc);
        let us = self.ui_scale;
        let (bx, by, _bw, bh) = self.btn_box.borrow().get("highlight").copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let (sw, gap, pad) = (26.0, 4.0, 8.0);
        let w = 4.0 * sw + 3.0 * gap + 2.0 * pad;
        let h = 4.0 * sw + 3.0 * gap + 2.0 * pad + 34.0;
        let x = bx.min((self.room().0 - us * w - 8.0).max(0.0));
        let (up, at, _) = ui::combo::pop_place(by, by + bh, us * h, self.room().1);
        let now = self.fmt_now().highlight.as_deref().and_then(typeset::highlight_hex);
        let chosen = self.last_colour.get("sp-highlight").map(|k| k.to_ascii_uppercase());
        let kbd = self.pick_kbd.then_some(self.pick_sel);
        let mut grid = div().flex().flex_row().flex_wrap().gap(px(us * gap)).w(px(us * (4.0 * sw + 3.0 * gap)));
        for (i, (_, hex)) in typeset::HIGHLIGHT_COLOURS.iter().enumerate() {
            let on = now.as_deref() == Some(*hex) || (self.pen.is_some() && chosen.as_deref() == Some(*hex));
            let rgb = u32::from_str_radix(hex, 16).unwrap_or(0);
            let key = hex.to_string();
            grid = grid.child(
                div().id(SharedString::from(format!("hl-{hex}"))).w(px(us * sw)).h(px(us * sw)).flex_none().cursor_pointer()
                    .bg(crate::dk::lc(rgb)).border_1()
                    .border_color(if on || kbd == Some(i + 1) { c.accent } else { c.border })
                    .when(on || kbd == Some(i + 1), |d| d.border_2())
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
                        cx.stop_propagation();
                        t.choose_list("sp-highlight", &key, cx);
                        cx.notify();
                    })),
            );
        }
        let hover = c.hover;
        let panel = div().id("highlight-palette").absolute().left(px(x)).occlude()
            .p(px(us * pad)).flex().flex_col().gap(px(us * 6.0))
            .rounded(px(us * 4.0)).bg(gpui::white()).border_1().border_color(c.border).shadow_md()
            .text_size(px(us * 12.0)).text_color(crate::dk::lc(0x444444))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(grid)
            .child(div().h(px(1.0)).bg(c.border))
            .child(
                div().id("hl-none").h(px(us * 22.0)).flex().items_center().px(px(us * 4.0)).cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .when(kbd == Some(0), |d| d.bg(hover))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|t, _, _, cx| {
                        cx.stop_propagation();
                        t.choose_list("sp-highlight", "none", cx);
                        cx.notify();
                    }))
                    .child(ui::t!("rp_no_fill").to_string()),
            );
        if up { panel.bottom(px(at)) } else { panel.top(px(at)) }
    }

    /// The palette inside the right panel under a colour button
    pub(crate) fn rp_palette(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, now: Option<String>) -> gpui::Div {
        let theme = self.pal_theme();
        let spec = ui::palette::Spec {
            top: Some((ui::t!("rp_no_fill").into(), None)),
            theme: &theme,
            recent: &self.recent_colours,
            selected: now.as_deref(),
            extra: &[],
            labels: Self::pal_labels(),
        };
        div().child(ui::palette::palette(&format!("rp-pal-{id}"), &spec, &look.c, look.us, cx, move |this: &mut Writer, pick, cx| {
            match pick {
                ui::palette::Pick::Top => this.rp_set_colour(id, None),
                ui::palette::Pick::Color(h) => {
                    let v = u32::from_str_radix(&h, 16).ok();
                    this.rp_set_colour(id, v)
                }
                ui::palette::Pick::More => {
                    this.rp_combo = None;
                    this.open_colour_dlg(id, now_hex(this, id))
                }
                ui::palette::Pick::Extra(_) => {}
            }
            cx.notify();
        }))
    }

    /// The "More colors" window for the colour list or panel button `target`
    pub(crate) fn open_colour_dlg(&mut self, target: &'static str, now: Option<String>) {
        let now = now.or_else(|| self.pal_top(target).1);
        let mut d = crate::dialogs::Dlg::for_colour(target);
        let hex = now.clone().filter(|h| Hsb::from_hex(h, 0.0).is_some()).unwrap_or_else(|| "000000".into());
        d.s.insert("s-hex", hex.clone());
        d.s.insert("s-now", now.unwrap_or_default());
        self.dlg_pos = None;
        self.rp_field = None;
        self.rp_combo = None;
        self.dlg = Some(d);
    }

    /// OK of the colour window: the colour goes to where the window was opened from
    pub(crate) fn dlg_apply_colour(&mut self, d: &crate::dialogs::Dlg) {
        let Some(hsb) = d.s.get("s-hex").and_then(|h| Hsb::from_hex(h, 0.0)) else { return };
        let hex = hsb.hex();
        self.recent_colours.retain(|x| *x != hex);
        self.recent_colours.insert(0, hex.clone());
        self.recent_colours.truncate(10);
        let target = d.colour_target.unwrap_or("sp-fontcolor");
        if target.starts_with("sp-") {
            self.choose_split_list(target, &hex);
        } else {
            self.rp_set_colour(target, u32::from_str_radix(&hex, 16).ok());
        }
    }

    pub(crate) fn dlg_colour_window(&self, cx: &mut Context<Self>, look: &Look, dlg: &crate::dialogs::Dlg) -> gpui::Div {
        let us = look.us;
        let hex = dlg.s.get("s-hex").cloned().unwrap_or_default();
        let keep = dlg.n.get("d-hue").copied().unwrap_or(0.0);
        let hsb = Hsb::from_hex(&hex, keep).unwrap_or(Hsb::from_rgb(0, 0, 0, keep));
        let now = dlg.s.get("s-now").cloned().filter(|h| !h.is_empty());
        let picker = ui::colordlg::picker("wr-colour", &self.pal_state, hsb, &look.c, us, cx, |this: &mut Writer, h: Hsb, cx| {
            if let Some(d) = this.dlg.as_mut() {
                d.s.insert("s-hex", h.hex());
                d.n.insert("d-hue", h.h);
            }
            cx.notify();
        });
        // The right column of Euro-Office's window: "New", the two blocks, "Current", then the
        // boxes R, G, B and the six digits
        let mut row = |lab: &'static str, id: &'static str, top: f32| {
            div().flex().flex_row().items_center().pt(px(us * top))
                .child(div().w(px(us * 14.0)).flex_none().text_size(px(us * 12.0)).text_color(look.c.text).child(lab))
                .child(div().w(px(us * 67.0)).child(self.rp_text_field(cx, look, id)))
        };
        let side = div().flex().flex_col().ml(px(us * 4.0))
            .child(div().w(px(us * 67.0)).flex().flex_col()
                .child(ui::colordlg::caption(ui::t!("cd_new"), &look.c, us))
                .child(div().h(px(us * 4.0)))
                .child(ui::colordlg::preview(&hsb.hex(), now.as_deref(), &look.c, us))
                .child(div().h(px(us * 1.0)))
                .child(ui::colordlg::caption(ui::t!("cd_current"), &look.c, us)))
            .child(row("R", "s-r", 12.0))
            .child(row("G", "s-g", 3.0))
            .child(row("B", "s-b", 3.0))
            .child(row("#", "s-hex", 13.0));
        let body = div().flex().flex_row().items_start().child(picker).child(side);
        self.dlg_window_pub(cx, look, ui::t!("pal_more_colours"), 400.0, 310.0, body)
    }
}

/// Where the boxes R, G and B of the colour window keep their number: the channel of "s-hex"
fn channel_of(id: &str) -> Option<u32> {
    match id {
        "s-r" => Some(16),
        "s-g" => Some(8),
        "s-b" => Some(0),
        _ => None,
    }
}

impl Writer {
    /// The text shown in the box R, G or B of the colour window (None for any other box)
    pub(crate) fn colour_channel_text(&self, id: &str) -> Option<String> {
        let sh = channel_of(id)?;
        let v = self.dlg.as_ref()?.s.get("s-hex").and_then(|h| u32::from_str_radix(h.trim_start_matches('#'), 16).ok()).unwrap_or(0);
        Some(((v >> sh) & 0xFF).to_string())
    }

    /// A number typed in the box R, G or B goes into "s-hex". True when `id` was such a box.
    pub(crate) fn colour_channel_commit(&mut self, id: &str, text: &str) -> bool {
        let Some(sh) = channel_of(id) else { return false };
        let n: String = text.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
        if let (Ok(n), Some(d)) = (n.parse::<u32>(), self.dlg.as_mut()) {
            let v = d.s.get("s-hex").and_then(|h| u32::from_str_radix(h.trim_start_matches('#'), 16).ok()).unwrap_or(0);
            let v = (v & !(0xFF << sh)) | (n.min(255) << sh);
            d.s.insert("s-hex", format!("{v:06X}"));
        }
        true
    }
}

fn now_hex(this: &Writer, id: &str) -> Option<String> {
    this.rp_colour_now(id)
}

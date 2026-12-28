//! One button of the ribbon.
use super::layout::{EDIT_LOCKED, LARGE};
use super::*;
use ui::ribbonw as rw;

/// How a button is asked for. Without either it is large when its icon is one of [`LARGE`]
#[derive(Clone, Copy, Default)]
pub(super) struct Shape {
    /// The caption stands beside the icon
    pub(super) caption: bool,
    pub(super) small: bool,
}

impl Shape {
    pub(super) const SMALL: Shape = Shape { caption: false, small: true };
    pub(super) const CAPTION: Shape = Shape { caption: true, small: false };
}

pub(super) struct Built {
    pub(super) el: gpui::AnyElement,
    pub(super) width: f32,
    pub(super) large: bool,
}

/// What the buttons of the open tab have in common while the ribbon is drawn
pub(super) struct Buttons<'a> {
    pub(super) calc: &'a Calc,
    pub(super) chrome: &'a ui::theme::Chrome,
    pub(super) us: f32,
    pub(super) tab_name: &'static str,
    /// The buttons of the tab, and after them the ones the user added
    /// (`~/.config/aiseed-office/ribbon`)
    pub(super) items: Vec<&'static ribbon::Cmd>,
    /// The key hint of each button (Alt)
    hints: std::collections::HashMap<&'static str, String>,
    /// The look of the cell with the cursor, or of the text of the selected shape
    look: CellFormat,
    font: SharedString,
    size: SharedString,
    on_pivot: bool,
    /// Euro-Office dims Merge and Table while the selection is inside a table (Toolbar.js:
    /// ruleMerge, formatTableInfo !== null)
    in_table: bool,
    cell_editing: bool,
}

/// A press opens a list: the button carries an arrow
fn opens_list(id: &str) -> bool {
    Calc::MENU_IDS.contains(&id) || opened_id(id).is_some()
}

/// The menu a button opens in place of its own command
pub(crate) fn opened_id(id: &str) -> Option<&'static str> {
    Some(match id {
        // "cell-format" itself is the dialog
        "cell-format" => "format-menu",
        "fill-num" => "fill-menu",
        "direction" => "dir-menu",
        "pagemargins" => "margins-menu",
        "pageorient" => "orient-menu",
        "pagesize" => "size-menu",
        "printarea" => "area-menu",
        "inschart" => "chart-menu",
        "defname" => "names-menu",
        _ => return None,
    })
}

/// A split button acts at its icon and opens a list at its arrow: (what the icon does, what the
/// arrow opens)
fn split_of(id: &'static str) -> Option<(&'static str, &'static str)> {
    Some(match id {
        "paste" => ("paste", "paste-menu"),
        "sum" => ("sum", "sum-menu"),
        // Shows or hides the phonetic guide; the arrow lists show/hide, edit and the settings
        // window (Excel)
        "phonetic-show" => ("phonetic-show", "phonetic-menu"),
        // These apply the last colour; the arrow opens the palette
        "fontcolor" => ("fontcolor-now", id),
        "fillparag" => ("fillparag-now", id),
        "merge" => ("merge-now", id),
        "borders" => ("borders-now", id),
        "currency" => ("currency-now", id),
        "subscript" => ("subscript-now", id),
        _ => return None,
    })
}

/// The badge with the key hint, at the upper right. It does not stand out at the top, where it
/// would cover the tabs
fn badge(h: &str, us: f32) -> gpui::Div {
    div()
        .absolute()
        .top(px(0.0))
        .right(px(-2.0))
        .px_0p5()
        .rounded_sm()
        .bg(rgb(0x2B2F33))
        .text_color(rgb(0xF2F5F7))
        .text_size(px(us * 9.5))
        .child(SharedString::from(h.to_string()))
}

impl<'a> Buttons<'a> {
    pub(super) fn new(calc: &'a Calc, chrome: &'a ui::theme::Chrome, us: f32, hints: std::collections::HashMap<&'static str, String>) -> Buttons<'a> {
        let tab = calc.tab;
        let items = ribbon::calc_tabs()[tab].cmds.iter().chain(ribbon::user_cmds_for(ribbon::App::Calc, tab)).collect();
        let look = calc
            .shape_look_peek()
            .or_else(|| calc.shown_cell(calc.cursor).map(|c| c.fmt.clone()))
            .unwrap_or_default();
        // While the font or size list is open, the field shows what is typed into it
        // (Euro-Office's list has no filter box: the field itself is the edit box)
        let typed = |kind: &str| -> Option<SharedString> {
            let text = calc.pick_filter.as_ref().filter(|_| calc.pick.is_some() && calc.pick_kind == kind)?.text().to_string();
            (!text.is_empty()).then(|| text.into())
        };
        let font = typed("font").unwrap_or_else(|| calc.eff_font(&look).unwrap_or_else(|| "Noto Sans JP".into()).into());
        let size = typed("size").unwrap_or_else(|| {
            let pt = look.size_c.map_or(calc.default_pt(), |c| c as f32 / 100.0);
            if (pt - pt.round()).abs() < 0.05 { format!("{}", pt.round() as u32).into() } else { format!("{pt:.1}").into() }
        });
        Buttons {
            calc,
            chrome,
            us,
            tab_name: ribbon::skeleton()[tab].name,
            items,
            hints,
            look,
            font,
            size,
            on_pivot: calc.pivot_at(calc.cursor).is_some(),
            in_table: calc.sheet().tables.iter().any(|t| t.contains(calc.cursor)),
            cell_editing: calc.editing() || calc.edit_armed,
        }
    }

    pub(super) fn find(&self, id: &str) -> Option<&'static ribbon::Cmd> {
        self.items.iter().copied().find(|c| c.id == id)
    }

    /// Notes where the button is drawn. A list opens right under its button (`pop_under`), and
    /// tools/ribbon_sweep.py reads the places too
    pub(super) fn place_mark(&self, id: &'static str) -> impl IntoElement {
        let boxes = self.calc.btn_box.clone();
        gpui::canvas(
            move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                let at = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                boxes.borrow_mut().insert(id, at);
            },
            |_, _: (), _, _| {},
        )
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .size_full()
    }

    /// The name and the icon a button has now
    fn name_and_icon(&self, cmd: &ribbon::Cmd) -> (&'static str, &'static str) {
        // The record button becomes Stop while recording, and the pause
        // button becomes Resume while paused (Euro-Office: updateMacroState)
        match cmd.id {
            // The main part of the button applies the kind used last and shows its picture
            "subscript" if self.calc.last_vert == "super" => (ui::t!("superscript"), "superscript"),
            "macros-record" if self.calc.rec.is_some() => (ui::t!("macro_view_stop"), "macros-stop"),
            "macros-record" => (ui::t!("macro_view_record"), cmd.icon),
            "macros-pause" if self.calc.rec_paused => (ui::t!("macro_view_resume"), cmd.icon),
            _ => (cmd.label, cmd.icon),
        }
    }

    /// The list of the button is open: its caret is turned up
    fn is_open(&self, cmd: &ribbon::Cmd, opens: &str) -> bool {
        let arrow = matches!(cmd.id, "paste" | "sum" | "phonetic-show").then(|| split_of(cmd.id)).flatten();
        self.calc.list_open()
            && self.calc.open_btn.is_some_and(|b| b == opens || arrow.is_some_and(|(_, menu)| b == menu))
    }

    /// A toggle stays pressed while it is on
    fn is_pressed(&self, cmd: &ribbon::Cmd) -> bool {
        let calc = self.calc;
        (cmd.kind == ribbon::Kind::Toggle && calc.is_on(cmd.id))
            || match cmd.id {
                "macros-record" => calc.rec.is_some(),
                // The one in effect is pressed
                "view-normal" => !calc.page_preview,
                "view-pagebreak" => calc.page_preview,
                // While the cursor is in a merged range (Euro-Office)
                "merge" => calc.merge_of(calc.cursor).is_some(),
                _ => false,
            }
            || Calc::fmt_is_on(cmd.id, &self.look)
    }

    /// The situation gives the button no meaning. It is dimmed but can be pressed: the command
    /// says why it refuses
    fn is_dimmed(&self, id: &str) -> bool {
        (self.on_pivot && Calc::PIVOT_LOCKED.contains(&id))
            || (self.calc.sheet().data.is_some() && Calc::large_locked(id))
            || (self.in_table && matches!(id, "merge" | "instable"))
            || !self.calc.can_press(id)
            // Pause is for a recording that is going on
            || (id == "macros-pause" && self.calc.rec.is_none())
    }

    /// `place`: the name the place of the button is noted under (its menu, when it opens one)
    fn with_place_and_hint(&self, b: gpui::Stateful<gpui::Div>, id: &str, place: &'static str) -> gpui::Stateful<gpui::Div> {
        b.relative().child(self.place_mark(place)).children(self.hints.get(id).map(|h| badge(h, self.us)))
    }

    fn with_tooltip(&self, b: gpui::Stateful<gpui::Div>, label: &'static str, cx: &mut Context<Calc>) -> gpui::AnyElement {
        let us = self.us;
        // The name of the button under the pointer goes to the status bar
        let hover = cx.listener(move |this: &mut Calc, on: &bool, _, cx| {
            if *on {
                this.hover_hint = Some(label);
            } else if this.hover_hint == Some(label) {
                this.hover_hint = None;
            }
            cx.notify()
        });
        b.on_hover(hover)
            .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), us)).into())
            .tooltip_show_delay(std::time::Duration::from_millis(150))
            .into_any_element()
    }

    pub(super) fn button(&self, cmd: &ribbon::Cmd, shape: Shape, cx: &mut Context<Calc>) -> Built {
        let us = self.us;
        let opens = opened_id(cmd.id).unwrap_or(cmd.id);
        // The element key must be unique in the row, not the icon name: two buttons
        // with the same icon would lose the press of the later one
        let key = SharedString::from(format!("h-{}", if cmd.id.is_empty() { cmd.label } else { cmd.id }));
        let open = self.is_open(cmd, opens);
        rw::set_open_menu(open.then(|| key.to_string()));
        match cmd.id {
            "fontname" => return self.combo(cmd, key, rw::FONT_NAME_W, self.font.clone(), open, cx),
            "fontsize" => return self.combo(cmd, key, rw::FONT_SIZE_W, self.size.clone(), open, cx),
            "format" => return self.combo(cmd, key, rw::NUMBER_FORMAT_W, self.calc.numfmt_label().into(), open, cx),
            // The View tab's switches are check boxes (Euro-Office: Formula bar, Headings,
            // Gridlines, Zeros, Toolbar, Status bar, Left and Right panel)
            "formula-bar" | "show-toolbar" | "print-gridlines" | "print-headings" | "cell-lock" | "cell-hide-formula"
            | "show-headings" | "show-gridlines" | "show-zeros" | "show-left" | "show-right"
                if shape.caption =>
            {
                return self.check_box(cmd, key, cx)
            }
            _ => {}
        }
        let (label, icon) = self.name_and_icon(cmd);
        let has_icon = ui::icons::find(icon).is_some();
        let large = !shape.small && !shape.caption && has_icon && LARGE.contains(&icon);
        // (a button the screen cannot run is dead)
        let usable = cmd.ready && Calc::HANDLED.contains(&cmd.id) && !(self.cell_editing && EDIT_LOCKED.contains(&cmd.id));
        let st = rw::State { on: self.is_pressed(cmd), disabled: !usable };
        let menu = opens_list(cmd.id);
        let split = split_of(cmd.id);
        let does = split.map_or(opens, |(does, _)| does);
        let run = |id: &'static str| move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon(id, 0.0, cx);
        let caption = eo_caption(cmd.id).unwrap_or(label);
        let (b, width) = if cmd.id == "remove-arrows" && shape.caption && has_icon {
            // Euro-Office's captioned split button: the main part removes all arrows, the
            // arrow part opens the list of the three kinds
            let b = rw::split_button_caption(key, icon, caption, st, self.chrome, us, cx, run("remove-arrows-now"), run("remove-arrows"));
            (b, rw::split_caption_width(caption, us))
        } else if let Some((_, list)) = split.filter(|_| has_icon && !large) {
            let b = rw::split_button_bar(key, icon, self.colour_bar(cmd.id), st, self.chrome, us, cx, run(does), run(list));
            (b, rw::small_width(true, None, true, us))
        } else if large {
            let shown = self.large_caption(cmd.id, caption);
            let widest = shown.split('\n').max_by_key(|l| l.chars().count()).unwrap_or("");
            let w = rw::large_width(widest, us);
            (rw::large_button(key, icon, &shown, menu, st, w, self.chrome, us, cx, run(does)), w)
        } else {
            // A caption goes beside the icon when asked for, and a button with no icon
            // in the set is its caption
            let caption = (shape.caption || !has_icon).then_some(caption);
            let b = rw::small_button(key, has_icon.then_some(icon), caption, menu, st, self.chrome, us, cx, run(does));
            (b, rw::small_width(has_icon, caption, menu, us))
        };
        let dimmed = usable && self.is_dimmed(cmd.id);
        let b = self.with_place_and_hint(b, cmd.id, opens).when(dimmed, |d| d.opacity(self.chrome.disabled_opacity));
        Built { el: self.with_tooltip(b, label, cx), width, large }
    }

    /// Font name, font size and number format are combo boxes that show the value of the current
    /// cell (Euro-Office: slot-field-fontname, -fontsize, slot-btn-format)
    fn combo(&self, cmd: &ribbon::Cmd, key: SharedString, width: f32, value: SharedString, open: bool, cx: &mut Context<Calc>) -> Built {
        let (us, id) = (self.us, cmd.id);
        let number_format = id == "format";
        let combo = ui::controls::combo(
            SharedString::from(format!("{key}-combo")),
            value,
            // The number format box has the focus border while its list is open
            // (Euro-Office); the font boxes get theirs from the combo itself
            open && number_format,
            !(self.cell_editing && number_format),
            self.chrome,
            us,
            cx,
            move |this: &mut Calc, cx| this.run_from_ribbon(id, 0.0, cx),
        );
        let b = div().id(gpui::ElementId::Name(key)).w(px(us * width)).flex_none().child(combo);
        let b = self.with_place_and_hint(b, id, id);
        Built { el: self.with_tooltip(b, cmd.label, cx), width: us * width, large: false }
    }

    fn check_box(&self, cmd: &ribbon::Cmd, key: SharedString, cx: &mut Context<Calc>) -> Built {
        let (us, id) = (self.us, cmd.id);
        let usable = cmd.ready && Calc::HANDLED.contains(&id);
        let label = eo_caption(id).unwrap_or(cmd.label);
        let b = rw::check_box(key, label, self.calc.is_on(id), !usable, self.chrome, us, cx, move |this: &mut Calc, _on, cx| {
            this.run_from_ribbon(id, 0.0, cx)
        });
        // The box, its gap and the caption
        let width = us * (16.0 + 10.0) + rw::text_width(label, rw::TEXT) * us;
        let el = div().flex_none().w(px(width)).child(self.with_place_and_hint(b, id, id));
        Built { el: el.into_any_element(), width, large: false }
    }

    /// The font colour and fill colour buttons carry a bar of the last colour (Euro-Office)
    fn colour_bar(&self, id: &str) -> Option<gpui::Rgba> {
        let last = match id {
            "fontcolor" => &self.calc.last_font_color,
            "fillparag" => &self.calc.last_fill_color,
            _ => return None,
        };
        let colour = last.as_deref().and_then(|h| u32::from_str_radix(h, 16).ok());
        Some(colour.map_or(gpui::rgba(0), gpui::rgb))
    }

    /// The caption of a large button, with its line break
    fn large_caption(&self, id: &str, caption: &'static str) -> SharedString {
        match id {
            // Euro-Office captions the Format button "Format", not "Format cells"
            "cell-format" => ui::t!("ctx_clear_format").into(),
            // "Comment" on the Insert tab, "Add comment" on the Collaboration tab
            "co-addcomment" if self.tab_name == "Insert" => ui::t!("cap_comment").into(),
            // Euro-Office breaks a caption with a space in it (Watch Window) over two lines
            "watch" => caption.replace(' ', "\n").into(),
            // This one breaks at its last space (改ページ / プレビュー)
            "view-pagebreak" => match caption.rsplit_once(' ') {
                Some((a, b)) => format!("{a}\n{b}").into(),
                None => caption.into(),
            },
            _ => caption.into(),
        }
    }
}

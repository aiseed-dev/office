//! The groups of buttons of the open tab. They go to the shared card, and those that do not fit
//! move into its "more" panel.
use super::button::{Built, Buttons, Shape};
use super::layout::{HomeGroup, HOME_GROUPS, MACRO_BUTTONS, NOT_ON_HOME, TAB_ROWS};
use super::*;
use std::collections::HashSet;
use ui::ribbonw::{self as rw, Group};

/// How the buttons of two rows stand
#[derive(Clone, Copy, PartialEq)]
enum Slots {
    /// Each as wide as it is, with a gap between two
    Own,
    /// Euro-Office's slot widths (toolbar.less `.btn-slot`): a plain button 24 px, a split button
    /// 40, `split-small` 30, `split-large` 41, side by side with no gap. The font group does not
    /// have them: it keeps the margin that `.font-attr` gives (4 px, 2 px after a split button)
    Fixed,
    /// In columns, each as wide as the wider of its two buttons
    Columns,
}

fn slot_width(id: &str, us: f32, own: f32) -> f32 {
    match id {
        "top" | "middle" | "bottom" | "wrap" | "align-left" | "align-center" | "align-right" | "align-just" | "align-dist"
        | "percents" | "comma" | "digit-dec" => us * 30.0,
        "currency" => us * 41.0,
        _ => own,
    }
}

/// The clipboard group: Copy above Paste, Cut above Format painter
const CLIPBOARD: [[&str; 2]; 2] = [["copy", "cut"], ["paste", "copystyle"]];

impl Buttons<'_> {
    /// The card with the groups of the open tab
    pub(super) fn card(&self, cx: &mut Context<Calc>) -> gpui::AnyElement {
        if self.tab_name == "Home" {
            return self.home_card(cx);
        }
        match TAB_ROWS.iter().find(|(name, _)| *name == self.tab_name) {
            Some((_, row)) => self.table_card(row, cx),
            None => self.plain_card(cx),
        }
    }

    fn room(&self) -> f32 {
        self.calc.ribbon_room_w() - self.us * 32.0 + self.us * rw::TRAIL_W
    }

    /// The width a group takes besides its buttons: the line after it with its two sides
    fn line_width(&self) -> f32 {
        self.us * (1.0 + 2.0 * rw::GROUP_PAD)
    }

    fn group(&self, buttons: impl IntoElement, width: f32) -> Group {
        let el = div().flex().flex_row().items_center().child(buttons).child(rw::group_gap(self.chrome, self.us));
        Group { el: el.into_any_element(), width: width + self.line_width() }
    }

    /// The buttons that no group names (the user's own buttons too). They are never dropped
    /// silently; only those of the document screen that this screen does not handle are left out
    fn not_named(&self, named: &HashSet<&str>) -> Vec<&'static ribbon::Cmd> {
        let ours = |c: &&ribbon::Cmd| c.id.starts_with(ribbon::USER_PREFIX) || Calc::HANDLED.contains(&c.id);
        self.items.iter().copied().filter(|c| !named.contains(c.id)).filter(ours).collect()
    }

    /// Small buttons in a row, and how wide they are
    fn small_row(&self, cmds: &[&ribbon::Cmd], shape: Shape, cx: &mut Context<Calc>) -> (gpui::Div, f32) {
        let gap = self.us * rw::BTN_GAP;
        let mut row = div().flex().flex_row().items_center().gap(px(gap));
        let mut width = 0.0f32;
        for (n, cmd) in cmds.iter().enumerate() {
            let b = self.button(cmd, shape, cx);
            row = row.child(b.el);
            width += b.width + if n > 0 { gap } else { 0.0 };
        }
        (row, width)
    }

    /// Two rows of small buttons, one over the other. `None` when they hold no button
    fn two_rows(&self, rows: [Vec<&ribbon::Cmd>; 2], slots: Slots, cx: &mut Context<Calc>) -> Option<Group> {
        if rows.iter().all(|r| r.is_empty()) {
            return None;
        }
        let us = self.us;
        let built = rows.map(|r| {
            let buttons = r.into_iter().map(|c| (c.id, self.button(c, Shape::SMALL, cx)));
            buttons.collect::<Vec<(&str, Built)>>()
        });
        let columns: Vec<f32> = (0..built[0].len().max(built[1].len()))
            .map(|i| built.iter().filter_map(|r| r.get(i)).map(|(_, b)| b.width).fold(0.0, f32::max))
            .collect();
        let gap = match slots {
            Slots::Own => us * rw::BTN_GAP,
            Slots::Fixed => 0.0,
            Slots::Columns => us * 10.0,
        };
        let mut col = div().flex().flex_col().gap(px(us * rw::ROW_GAP));
        let mut widest = 0.0f32;
        for r in built {
            let mut row = div().flex().flex_row().items_center().gap(px(gap)).h(px(us * rw::SMALL_H));
            let mut width = 0.0f32;
            for (i, (id, b)) in r.into_iter().enumerate() {
                let slot = match slots {
                    Slots::Own => b.width,
                    Slots::Fixed => slot_width(id, us, b.width),
                    Slots::Columns => columns[i],
                };
                row = match slots {
                    Slots::Own => row.child(b.el),
                    // The button stands at the left of its slot
                    _ => row.child(div().w(px(slot)).flex_none().flex().justify_start().child(b.el)),
                };
                width += slot + if i > 0 { gap } else { 0.0 };
            }
            widest = widest.max(width);
            col = col.child(row);
        }
        Some(self.group(col, widest))
    }

    /// Euro-Office's static panel: the clipboard group stands at the left of every tab but Home,
    /// which has the same group in its own table
    fn clipboard(&self, cx: &mut Context<Calc>) -> Option<Group> {
        let find = |id: &str| ribbon::calc_tabs().iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == id);
        let rows = CLIPBOARD.map(|ids| ids.iter().filter_map(|id| find(id)).collect::<Vec<_>>());
        if rows.iter().any(|r| r.len() != 2) {
            return None;
        }
        self.two_rows(rows, Slots::Columns, cx)
    }

    fn home_card(&self, cx: &mut Context<Calc>) -> gpui::AnyElement {
        let avail = self.room();
        // Large buttons lose their captions from the right before groups go to the more
        // panel (Euro-Office's narrow steps); the closure only builds, it changes nothing
        let groups = rw::build_fitting(avail, || {
            let mut named: HashSet<&str> = NOT_ON_HOME.iter().copied().collect();
            let mut groups: Vec<Group> = Vec::new();
            for g in HOME_GROUPS {
                match g {
                    HomeGroup::Pair(top, bottom) => {
                        named.extend(top.iter().chain(bottom.iter()).copied());
                        groups.extend(self.home_pair(top, bottom, cx));
                    }
                    HomeGroup::Large(id) => {
                        named.insert(id);
                        groups.extend(self.find(id).map(|cmd| self.home_large(cmd, cx)));
                    }
                    HomeGroup::Styles => {
                        let (el, width) = self.calc.cell_styles_gallery(self.chrome, self.us, cx);
                        groups.push(self.group(el, width));
                    }
                }
            }
            groups.extend(self.home_rest(&self.not_named(&named), cx));
            groups
        });
        self.finish(groups, &[], avail, cx)
    }

    fn home_pair(&self, top: &[&str], bottom: &[&str], cx: &mut Context<Calc>) -> Option<Group> {
        let rows = [top, bottom].map(|ids| ids.iter().filter_map(|id| self.find(id)).collect::<Vec<_>>());
        let slots = match top.first() {
            Some(&"copy") if rows.iter().all(|r| r.len() == 2) => Slots::Columns,
            Some(&"top" | &"format") => Slots::Fixed,
            _ => Slots::Own,
        };
        self.two_rows(rows, slots, cx)
    }

    fn home_large(&self, cmd: &ribbon::Cmd, cx: &mut Context<Calc>) -> Group {
        let b = self.button(cmd, Shape::default(), cx);
        let line = rw::group_gap_pad(self.chrome, self.us, rw::GROUP_PAD_LARGE);
        let el = div().flex().flex_row().items_center().child(b.el).child(line);
        Group { el: el.into_any_element(), width: b.width + self.us * (1.0 + 2.0 * rw::GROUP_PAD_LARGE) }
    }

    /// The buttons of the Home tab that its groups do not name, in two rows
    fn home_rest(&self, rest: &[&ribbon::Cmd], cx: &mut Context<Calc>) -> Option<Group> {
        if rest.is_empty() {
            return None;
        }
        let mut col = div().flex().flex_col().gap(px(self.us * rw::ROW_GAP));
        let mut widest = 0.0f32;
        for half in rest.chunks(rest.len().div_ceil(2)) {
            let (row, width) = self.small_row(half, Shape::SMALL, cx);
            widest = widest.max(width);
            col = col.child(row.h(px(self.us * rw::SMALL_H)));
        }
        Some(Group { el: col.into_any_element(), width: widest + self.line_width() })
    }

    /// A tab that [`TAB_ROWS`] lays out
    fn table_card(&self, row: &'static [&'static str], cx: &mut Context<Calc>) -> gpui::AnyElement {
        let avail = self.room();
        let (main, own) = match row.iter().position(|t| *t == "§") {
            Some(i) => (&row[..i], &row[i + 1..]),
            None => (row, &[][..]),
        };
        let build = |avail: f32, cx: &mut Context<Calc>| {
            rw::build_fitting(avail, || {
                let clipboard = self.clipboard(cx);
                clipboard.into_iter().chain(self.groups_of(main, cx)).collect()
            })
        };
        let mut groups = build(avail, cx);
        let mut extra = self.groups_of(own, cx);
        let mut named: HashSet<&str> = row.iter().map(|t| t.trim_start_matches('+')).collect();
        if row.contains(&"zoom-in") {
            named.extend(ZOOM_BUTTONS);
        }
        // Paste name is in the Named ranges list (as Euro-Office has it), so it
        // takes no room of its own in the Formula tab
        named.insert("paste-name");
        let rest = self.not_named(&named);
        if !rest.is_empty() {
            let (row, width) = self.small_row(&rest, Shape::default(), cx);
            let el = row.child(rw::group_gap(self.chrome, self.us)).into_any_element();
            extra.push(Group { el, width: width + self.line_width() });
        }
        // The buttons of this program that Euro-Office does not have go to the more panel
        // first. When they do not fit, the more button takes room of its own, so the groups of
        // Euro-Office (and their captions) are fitted to the row without it
        let all: f32 = groups.iter().chain(extra.iter()).map(|g| g.width).sum();
        if all > avail + 0.5 && !extra.is_empty() {
            groups = build(avail - self.us * (rw::MORE_W + rw::TRAIL_W), cx);
        }
        let low: Vec<usize> = (groups.len()..groups.len() + extra.len()).collect();
        groups.extend(extra);
        self.finish(groups, &low, avail, cx)
    }

    /// The groups of a table row: they end at each separator
    fn groups_of(&self, tokens: &[&'static str], cx: &mut Context<Calc>) -> Vec<Group> {
        let mut row = GroupRow::new(self);
        // The buttons that stand over each other, and the width of the widest
        let mut stack: Option<(Vec<gpui::AnyElement>, f32)> = None;
        for &token in tokens {
            match token {
                "‖" => row.end_group(),
                "[" => stack = Some((Vec::new(), 0.0)),
                "]" => {
                    if let Some((buttons, width)) = stack.take() {
                        let col = div().flex().flex_col().gap(px(self.us * rw::ROW_GAP)).children(buttons);
                        row.add(col.into_any_element(), width, Kind::Stack);
                    }
                }
                "zoom-in" => {
                    let (el, width) = self.zoom_box(cx);
                    row.add(el, width, Kind::Small);
                }
                _ => {
                    let id = token.trim_start_matches('+');
                    let Some(cmd) = self.find(id) else { continue };
                    let b = self.button(cmd, Shape { caption: id != token, small: stack.is_some() }, cx);
                    match stack.as_mut() {
                        Some((buttons, width)) => {
                            buttons.push(b.el);
                            *width = width.max(b.width);
                        }
                        None => row.add(b.el, b.width, if b.large { Kind::Large } else { Kind::Small }),
                    }
                }
            }
        }
        row.end_group();
        row.groups
    }

    /// Euro-Office's Zoom is a combo box with the caption "Zoom" under it. It stands for the
    /// [`ZOOM_BUTTONS`]
    fn zoom_box(&self, cx: &mut Context<Calc>) -> (gpui::AnyElement, f32) {
        let (us, calc) = (self.us, self.calc);
        let caption = ui::t!("cap_zoom");
        let width = us * rw::ZOOM_W.max(rw::text_width(caption, rw::TEXT) + 8.0);
        let value: SharedString = format!("{}%", (calc.zoom * 100.0).round() as u32).into();
        let field = match calc.name_edit.as_ref().filter(|_| calc.zoom_typing) {
            // Typing a number: Enter applies it, Esc leaves it
            Some(ed) => {
                let text = SharedString::from(crate::form::with_caret(ed, true));
                div().w(px(us * rw::ZOOM_W)).child(ui::controls::field(text, true, true, self.chrome, us))
            }
            None => {
                let enabled = !calc.dialog_open();
                let combo = ui::controls::combo("h-zoom-combo-box", value, false, enabled, self.chrome, us, cx, |this: &mut Calc, cx| {
                    this.run_from_ribbon("zoom-menu", 0.0, cx)
                });
                // The text part (not the arrow) takes typing
                let text = enabled.then(|| {
                    div()
                        .id("h-zoom-text")
                        .absolute()
                        .top_0()
                        .left_0()
                        .bottom_0()
                        .w(px(us * (rw::ZOOM_W - 16.0)))
                        .cursor_text()
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.commit();
                            this.zoom_typing = true;
                            this.name_edit = Some(Editor::new(&format!("{}", (this.zoom * 100.0).round() as u32)));
                            cx.notify();
                        }))
                });
                div().relative().w(px(us * rw::ZOOM_W)).child(combo).child(self.place_mark("zoom-menu")).children(text)
            }
        };
        let el = div()
            .id("h-zoom-combo")
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(us * 4.0))
            .w(px(width))
            .flex_none()
            .child(field)
            .child(div().text_size(px(us * rw::TEXT)).child(caption));
        (el.into_any_element(), width)
    }

    /// The other tabs (the context tabs and the user's Python buttons): one group of buttons
    fn plain_card(&self, cx: &mut Context<Calc>) -> gpui::AnyElement {
        let is_macro = |c: &&ribbon::Cmd| MACRO_BUTTONS.contains(&c.id);
        let mut cmds: Vec<&ribbon::Cmd> = self.items.iter().copied().filter(|c| !is_macro(c)).collect();
        cmds.extend(MACRO_BUTTONS.iter().filter_map(|id| self.find(id)));
        let avail = self.room();
        let groups = rw::build_fitting(avail, || {
            let clipboard = self.clipboard(cx);
            clipboard.into_iter().chain([self.plain_group(&cmds, cx)]).collect()
        });
        self.finish(groups, &[], avail, cx)
    }

    fn plain_group(&self, cmds: &[&ribbon::Cmd], cx: &mut Context<Calc>) -> Group {
        let gap = self.us * rw::BTN_GAP;
        let mut row = div().flex().flex_row().items_center().gap(px(gap));
        let mut width = 0.0f32;
        let mut n = 0usize;
        let mut it = cmds.iter().peekable();
        while let Some(cmd) = it.next() {
            // A separator, Macros (large), and Record macro over Pause recording as two small
            // buttons with captions, as on Euro-Office's View tab
            if cmd.id == "macros" && n > 0 {
                row = row.child(rw::group_gap(self.chrome, self.us));
                width += self.line_width();
            }
            let w = if cmd.id == "macros-record" {
                let record = self.button(cmd, Shape::CAPTION, cx);
                let pause = it.next_if(|c| c.id == "macros-pause").map(|c| self.button(c, Shape::CAPTION, cx));
                let w = pause.as_ref().map_or(record.width, |p| p.width.max(record.width));
                let col = div().flex().flex_col().gap(px(self.us * rw::ROW_GAP));
                row = row.child(col.child(record.el).children(pause.map(|p| p.el)));
                w
            } else {
                let b = self.button(cmd, Shape::default(), cx);
                row = row.child(b.el);
                b.width
            };
            width += w + if n > 0 { gap } else { 0.0 };
            n += 1;
        }
        Group { el: row.into_any_element(), width: width + self.line_width() }
    }

    /// `low`: the groups that go to the more panel first
    fn finish(&self, groups: Vec<Group>, low: &[usize], avail: f32, cx: &mut Context<Calc>) -> gpui::AnyElement {
        rw::card_with_low("ribbon", groups, low, avail, self.calc.more_open, self.chrome, self.us, cx, |this: &mut Calc, open, _cx| {
            this.more_open = open
        })
        .into_any_element()
    }
}

/// The buttons the Zoom box stands for
const ZOOM_BUTTONS: [&str; 3] = ["zoom-in", "zoom-out", "zoom100"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Large,
    Small,
    /// Small buttons that stand over each other
    Stack,
}

/// Puts the buttons of a table row into groups
struct GroupRow<'a> {
    buttons: &'a Buttons<'a>,
    groups: Vec<Group>,
    /// The buttons of the group so far
    now: Vec<gpui::AnyElement>,
    width: f32,
    /// The kind of the button before
    before: Option<Kind>,
    /// The group holds a button that is not large
    small: bool,
    /// So did the group before (the clipboard group does)
    group_before_small: bool,
}

impl<'a> GroupRow<'a> {
    fn new(buttons: &'a Buttons<'a>) -> GroupRow<'a> {
        GroupRow { buttons, groups: Vec::new(), now: Vec::new(), width: 0.0, before: None, small: false, group_before_small: true }
    }

    fn add(&mut self, el: gpui::AnyElement, width: f32, kind: Kind) {
        let us = self.buttons.us;
        // Two large buttons stand 1 px apart. A column of small buttons is a group of
        // its own in Euro-Office: 10 px from the next column, 10 px before it and 6 px
        // before a large button; other buttons 4 px
        let gap = match (self.before, kind) {
            (None, _) => 0.0,
            (Some(Kind::Large), Kind::Large) => us * rw::LARGE_GAP,
            (_, Kind::Stack) => us * 10.0,
            (Some(Kind::Stack), Kind::Large) => us * 6.0,
            _ => us * rw::BTN_GAP,
        };
        self.width += width + gap;
        self.small |= kind != Kind::Large;
        self.before = Some(kind);
        self.now.push(div().ml(px(gap)).child(el).into_any_element());
    }

    fn end_group(&mut self) {
        if self.now.is_empty() {
            return;
        }
        let us = self.buttons.us;
        // A group of large buttons only pads 6 px at each side of its line, a group
        // with small buttons 10 px (`.group`, `.group.small`)
        let pad = if self.small { rw::GROUP_PAD } else { rw::GROUP_PAD_LARGE };
        // Between a large and a small group the line has 6 px on the side of the
        // large one and 10 px on the other: this group's left margin moves by 4 px
        let shift = match (self.group_before_small, self.small) {
            (false, true) => us * 4.0,
            (true, false) => -us * 4.0,
            _ => 0.0,
        };
        let el = div()
            .flex()
            .flex_row()
            .items_center()
            .ml(px(shift))
            .children(std::mem::take(&mut self.now))
            .child(rw::group_gap_pad(self.buttons.chrome, us, pad));
        self.groups.push(Group { el: el.into_any_element(), width: self.width + us * (1.0 + 2.0 * pad) + shift });
        self.group_before_small = self.small;
        (self.width, self.before, self.small) = (0.0, None, false);
    }
}

//! The ribbon of the writer, built from `ui::ribbonw` like Euro-Office's: groups in a card,
//! large buttons with captions that wrap onto two lines, small buttons in stacks, check boxes,
//! the font combo boxes and the paragraph styles gallery. A group that does not fit the window
//! goes to the "more" panel.
//!
//! The tabs are tables of tokens (see [`from_table`]); the Home tab is built in
//! [`Writer::home_groups`] because the gallery and the combo boxes need the document's state.

use crate::*;
use gpui::{div, prelude::*, AnyElement, Context};
use crate::view::Tip;
use ui::ribbonw as rw;

/// A small cell inside a stack
#[derive(Clone, Copy, Debug)]
pub(crate) enum Sm {
    /// A button: id, with its caption or not
    Btn(&'static str, bool),
    /// A check box
    Chk(&'static str),
    Font,
    Size,
    
    Hf(&'static str),
    /// A box with a label and up and down arrows: `il` and `ir` (the paragraph's left and
    /// right indent) and `sb` and `sa` (the space before and after it), of the Layout tab
    Spin(&'static str),
    /// The zoom box of the View tab
    Zoom,
    /// The caption under the zoom box
    ZoomCap,
}

/// One element of a group
#[derive(Clone, Debug)]
pub(crate) enum Cell {
    /// A large button: id and the caption in Japanese (looked up in the translation table)
    Large(&'static str, &'static str),
    /// Rows of small cells that stand over each other
    Rows(Vec<Vec<Sm>>),
    /// The paragraph styles gallery
    Gallery,
}

pub(crate) type Grp = Vec<Cell>;

/// Turns a row table of the tabs into groups. `"‖"` ends a group, `"["` and `"]"` hold small
/// buttons that stand over each other, `"+id"` is a small button with its caption, `"?id"` a
/// check box, and an item with a caption is a large button. Small buttons without a caption
/// that stand together make one row.
pub(crate) fn from_table(items: &[(&'static str, Option<&'static str>)]) -> Vec<Grp> {
    let mut groups: Vec<Grp> = vec![Vec::new()];
    let mut stack: Option<Vec<Vec<Sm>>> = None;
    let mut run: Vec<Sm> = Vec::new();
    fn flush(g: &mut Grp, run: &mut Vec<Sm>) {
        if !run.is_empty() {
            g.push(Cell::Rows(vec![std::mem::take(run)]));
        }
    }
    for &(id, big) in items {
        let g = groups.last_mut().unwrap();
        match id {
            "‖" => {
                flush(g, &mut run);
                groups.push(Vec::new());
            }
            "[" => {
                flush(g, &mut run);
                stack = Some(Vec::new());
            }
            "]" => {
                if let Some(rows) = stack.take() {
                    g.push(Cell::Rows(rows));
                }
            }
            _ => {
                let sm = if let Some(r) = id.strip_prefix('#') {
                    if r == "zoom" { Sm::Zoom } else if r == "zoomcap" { Sm::ZoomCap } else { Sm::Spin(r) }
                } else if let Some(r) = id.strip_prefix('+') {
                    Sm::Btn(r, true)
                } else if let Some(r) = id.strip_prefix('?') {
                    Sm::Chk(r)
                } else if let Some(cap) = big {
                    flush(g, &mut run);
                    g.push(Cell::Large(id, cap));
                    continue;
                } else {
                    Sm::Btn(id, false)
                };
                match stack.as_mut() {
                    Some(rows) => rows.push(vec![sm]),
                    None => run.push(sm),
                }
            }
        }
    }
    let g = groups.last_mut().unwrap();
    flush(g, &mut run);
    groups.retain(|g| !g.is_empty());
    groups
}

impl Writer {
    /// The command `id` as the ribbon shows it: the entry of the tab's table, ready only when it
    /// can be used here, with the recording buttons changing with the recording state.
    pub(crate) fn rb_cmd(&self, id: &str) -> Option<ribbon::Cmd> {
        let cmd = ribbon::writer_tabs()[self.tab]
            .cmds
            .iter()
            .find(|c| c.id == id || (!c.ready && c.icon == id))
            .copied()
            .or_else(|| {
                // The Home tab keeps buttons of other tabs' tables (the commands are shared)
                ribbon::writer_tabs().iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == id).copied()
            })?;
        let cmd = ribbon::Cmd { ready: self.usable_here(&cmd), ..cmd };
        Some(match cmd.id {
            "macros-record" if self.rec.is_some() => ribbon::Cmd { label: ui::t!("macro_view_stop"), icon: "macros-stop", ..cmd },
            "macros-record" => ribbon::Cmd { label: ui::t!("macro_view_record"), ..cmd },
            "macros-pause" if self.rec.as_ref().is_some_and(|r| r.paused) => {
                ribbon::Cmd { label: ui::t!("macro_view_resume"), ..cmd }
            }
            // Euro-Office's Comment button on the Insert tab has the blue plus badge
            "co-addcomment" => ribbon::Cmd { icon: "co-addcomment", ..cmd },
            _ => cmd,
        })
    }

    /// A mark that records where the button is, so that its drop-down list opens under it
    fn rb_mark(&self, id: &'static str) -> gpui::Canvas<()> {
        let rec = self.btn_box.clone();
        // The drop-downs are drawn at the root: a part with a ribbon does not start at the
        // window's top-left corner, so its buttons are noted relative to its root
        let root = self.root_box.clone();
        let rel = self.part_ribbon();
        gpui::canvas(
            move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                let (ox, oy) = if rel { let r = root.get(); (r.0, r.1) } else { (0.0, 0.0) };
                rec.borrow_mut().insert(id, (f32::from(b.origin.x) - ox, f32::from(b.origin.y) - oy, f32::from(b.size.width), f32::from(b.size.height)));
            },
            |_, _: (), _, _| {},
        )
    }

    fn rb_state(&self, cmd: &ribbon::Cmd, dlg_open: bool) -> rw::State {
        let on_of = cmd.kind == ribbon::Kind::Toggle && self.is_on(cmd.id);
        let on = cmd.ready && self.toggled(cmd.id);
        rw::State { on: on_of || on, disabled: !cmd.ready || dlg_open || !self.can_press(cmd.id) }
    }

    /// The colour bar under the font colour, highlight and shading icons, which shows the colour
    /// the next press applies (Euro-Office's `btn-color-value-line`): the last colour chosen in
    /// the list, and at first text colour 1, yellow and background colour 1.
    fn colour_bar(&self, id: &str, ch: &ui::theme::Chrome) -> Option<gpui::Rgba> {
        let kind = match id {
            "fontcolor" => "sp-fontcolor",
            "highlight" => "sp-highlight",
            "paracolor" => "sp-paracolor",
            _ => return None,
        };
        let v = self.last_colour_of(kind);
        let hex = match v.as_str() {
            "auto" => return Some(gpui::rgb(if ch.dark { 0xffffff } else { 0x000000 })),
            "none" => return None,
            h => u32::from_str_radix(h.trim_start_matches('#'), 16).ok()?,
        };
        Some(gpui::rgb(hex))
    }

    fn rb_menu(cmd: &ribbon::Cmd) -> bool {
        Writer::MENU_IDS.contains(&cmd.id)
    }

    /// The caption of a large button: the table's word in Japanese (Euro-Office's own), the
    /// command's label in the other languages
    fn rb_caption(cmd: &ribbon::Cmd, ja: &'static str) -> String {
        if ui::settings::language() == "ja" {
            let v = ui::tr(ja);
            if v == ja { ja.to_string() } else { v.to_string() }
        } else {
            cmd.label.to_string()
        }
    }

    fn rb_large(&self, id: &'static str, ja: &'static str, dlg_open: bool, ch: &ui::theme::Chrome, cx: &mut Context<Self>) -> Option<(AnyElement, f32)> {
        let us = self.ui_scale;
        let cmd = self.rb_cmd(id)?;
        let cap = Self::rb_caption(&cmd, ja);
        let w = rw::large_width(&cap, us);
        let st = self.rb_state(&cmd, dlg_open);
        let cid = cmd.id;
        let label = cmd.label;
        let b = rw::large_button(format!("rb-{cid}"), cmd.icon, &cap, Self::rb_menu(&cmd), st, w, ch, us, cx, move |v: &mut Writer, cx| v.run_from_ribbon(cid, cx))
            .relative()
            .child(self.rb_mark(cid).absolute().size_full())
            .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), us)).into())
            .tooltip_show_delay(std::time::Duration::from_millis(150));
        Some((b.into_any_element(), w))
    }

    fn rb_small(&self, sm: Sm, dlg_open: bool, ch: &ui::theme::Chrome, cx: &mut Context<Self>) -> Option<(AnyElement, f32)> {
        let us = self.ui_scale;
        match sm {
            Sm::Btn(id, with_caption) => {
                let cmd = self.rb_cmd(id)?;
                let has_icon = ui::icons::find(cmd.icon).is_some();
                let cap = (with_caption || !has_icon).then_some(cmd.label);
                let menu = Self::rb_menu(&cmd);
                let w = rw::small_width(has_icon, cap, menu, us);
                let st = self.rb_state(&cmd, dlg_open);
                let (cid, label) = (cmd.id, cmd.label);
                let bar = self.colour_bar(cid, ch);
                // The icon acts and the arrow opens a list, as Euro-Office's split buttons
                if has_icon && cap.is_none() && Writer::SPLIT_IDS.contains(&cid) {
                    let arrow_id: &'static str = match cid {
                        "markers" => "sp-markers",
                        "numbering" => "sp-numbering",
                        "multilevels" => "sp-multilevels",
                        "linespace" => "sp-linespace",
                        "paracolor" => "sp-paracolor",
                        "borders" => "sp-borders",
                        "fontcolor" => "sp-fontcolor",
                        "hidenchars" => "sp-hidenchars",
                        _ => "sp-highlight",
                    };
                    let b = rw::split_button(
                        format!("rb-{cid}"),
                        cmd.icon,
                        st,
                        ch,
                        us,
                        cx,
                        move |v: &mut Writer, cx| v.run_from_ribbon(cid, cx),
                        move |v: &mut Writer, cx| v.run_from_ribbon(arrow_id, cx),
                    )
                    .relative()
                    .child(self.rb_mark(cid).absolute().size_full())
                    .children(bar.map(|c| div().absolute().left(px(us * 4.0)).bottom(px(us * 1.0)).w(px(us * 16.0)).h(px(us * 3.0)).bg(c)))
                    .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), us)).into())
                    .tooltip_show_delay(std::time::Duration::from_millis(150));
                    return Some((b.into_any_element(), rw::small_width(true, None, true, us)));
                }
                let b = rw::small_button(format!("rb-{cid}"), has_icon.then_some(cmd.icon), cap, menu, st, ch, us, cx, move |v: &mut Writer, cx| v.run_from_ribbon(cid, cx))
                    .relative()
                    .child(self.rb_mark(cid).absolute().size_full())
                    .children(bar.map(|c| div().absolute().left(px(us * 4.0)).bottom(px(us * 1.0)).w(px(us * 16.0)).h(px(us * 3.0)).bg(c)))
                    .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), us)).into())
                    .tooltip_show_delay(std::time::Duration::from_millis(150));
                Some((b.into_any_element(), w))
            }
            Sm::Chk(id) => {
                let cmd = self.rb_cmd(id)?;
                let w = us * (16.0 + 8.0 + rw::text_width(cmd.label, rw::TEXT)) + 16.0;
                let cid = cmd.id;
                let el = rw::check_box(format!("rb-{cid}"), cmd.label, self.toggled(cid), !cmd.ready || dlg_open, ch, us, cx, move |v: &mut Writer, _on, cx| v.run_from_ribbon(cid, cx)).pr(px(us * 8.0));
                Some((el.into_any_element(), w))
            }
            Sm::Hf(kind) => Some(self.rb_hf(kind, dlg_open, ch, cx)),
            Sm::Spin(id) => {
                let (label, v) = self.layout_spin_value(id);
                let _ = v;
                let text = self.rp_value_text(match id { "il" => "p-il", "ir" => "p-ir", "sb" => "p-sb", _ => "p-sa" });
                // Dimmed while a picture is selected: no paragraph is selected then, as in Euro-Office
                let locked = !selection_allows("lay-spin", self.selection_kind());
                let spin = ui::controls::spinner(format!("rb-spin-{id}"), text, false, ch, us, cx, move |view: &mut Writer, up, _cx| {
                    if !locked {
                        view.layout_spin(id, up)
                    }
                });
                // The label column is as wide as the longer label of the pair, as in Euro-Office
                let lw = if id == "il" || id == "ir" { rw::text_width(ui::t!("lay_ind_left"), rw::TEXT).max(rw::text_width(ui::t!("lay_ind_right"), rw::TEXT)) } else { rw::text_width(ui::t!("lay_space_before"), rw::TEXT).max(rw::text_width(ui::t!("lay_space_after"), rw::TEXT)) };
                let w = us * (lw + 8.0 + 66.0);
                let el = div().flex().flex_row().items_center().gap(px(us * 8.0)).text_size(px(us * rw::TEXT)).text_color(ch.text)
                    .child(div().w(px(us * lw)).whitespace_nowrap().child(label))
                    .child(div().w(px(us * 66.0)).child(spin))
                    .when(locked, |d| d.opacity(0.4));
                Some((el.into_any_element(), w + us * 4.0))
            }
            Sm::ZoomCap => {
                let w = us * rw::ZOOM_W;
                let t = if ui::settings::language() == "ja" { "ズーム" } else { "Zoom" }.to_string();
                Some((div().w(px(w)).flex().justify_center().text_size(px(us * rw::TEXT)).text_color(ch.text).child(t).into_any_element(), w))
            }
            Sm::Zoom => {
                // A combo with the list of percentages, as Euro-Office's zoom box
                let pct = (self.zoom * 100.0).round() as u32;
                let w = us * rw::ZOOM_W;
                let el = div().relative().w(px(w)).child(self.rb_mark("zoom").absolute().size_full()).child(ui::controls::combo(
                    "rb-zoom",
                    format!("{pct}%"),
                    self.open_list == Some("sp-zoom"),
                    !dlg_open,
                    ch,
                    us,
                    cx,
                    |v: &mut Writer, cx| v.run_from_ribbon("sp-zoom", cx),
                ));
                Some((el.into_any_element(), w))
            }
            Sm::Font | Sm::Size => {
                let font = matches!(sm, Sm::Font);
                let id: &'static str = if font { "fontname" } else { "fontsize" };
                let text = if font {
                    self.font_now()
                } else {
                    match self.size_now_opt() {
                        Some(s) if s.fract() == 0.0 => format!("{}", s as i32),
                        Some(s) => format!("{s}"),
                        None => String::new(),
                    }
                };
                let w = us * if font { rw::FONT_NAME_W } else { rw::FONT_SIZE_W };
                // Typing while the font list is open goes into the box, which then shows what
                // was typed (the list shows the names that contain it)
                let typed = self.font_filter.as_ref().filter(|_| self.open_list == Some(id)).filter(|e| !e.text().is_empty()).map(|e| {
                    let mut t = e.text().to_string();
                    let cur = e.cursor().min(t.len());
                    t.insert(cur, '|');
                    t
                });
                // Grey where the document cannot take a font (a Markdown document)
                let usable = !dlg_open && !self.md_refuses(id);
                let open_it = move |v: &mut Writer, cx: &mut gpui::Context<Writer>| v.run_from_ribbon(id, cx);
                let el = div().relative().w(px(w)).child(self.rb_mark(id).absolute().size_full());
                let el = match typed {
                    Some(t) => el.child(ui::controls::combo_typing(format!("rb-{id}"), t, usable, ch, us, cx, open_it)),
                    None => el.child(ui::controls::combo(format!("rb-{id}"), text, self.open_list == Some(id), usable, ch, us, cx, open_it)),
                };
                Some((el.into_any_element(), w))
            }
        }
    }

    /// The paragraph styles of the gallery with the look of each: the document's own styles
    /// (docx / odt named paragraph styles shown in the quick style list, in the document's
    /// order), behind the normal style and before the other defaults of the template (the headings, title, quote), as Euro-Office lists the styles of a document. Ids:
    /// `r0`..`r5` (normal, headings), `rt` title, `rq` quote, `n:<style id>` a named style.
    pub(crate) fn style_samples(&self, ch: &ui::theme::Chrome) -> (Vec<rw::Sample>, Vec<rw::SampleLook>) {
        let th = &self.tmpl;
        let hex = |c: &str| u32::from_str_radix(c.trim_start_matches('#'), 16).ok().map(gpui::rgb);
        // A colour that would vanish on the sample's background gives way to the text colour.
        // On the night theme Euro-Office draws the samples on white, like the paper, so the
        // colours of the styles stay as they are and the plain text is black
        let lum = |c: gpui::Rgba| 0.3 * c.r + 0.59 * c.g + 0.11 * c.b;
        let plain = if ch.dark { gpui::rgb(0x000000) } else { ch.text };
        let fit = |c: Option<gpui::Rgba>| match c {
            Some(c) if lum(c) < 0.8 => c,
            _ => plain,
        };
        let sample_bg = ch.dark.then(|| gpui::rgb(0xffffff));
        // The thumbnail uses the installed face that stands for the style's font, so that
        // bold and italic find a face
        let installed = |f: &str, bold: bool| -> Option<gpui::SharedString> {
            let (fam, _) = typeset::font::for_document(Some(f)).ok()?;
            let has_bold = typeset::font::faces(&fam.name).iter().any(|x| x.bold);
            if bold && !has_bold {
                // The screen cannot make a face bold: a family with a bold face stands in
                if let Some(a) = ui::uifont::ui_family() {
                    return Some(gpui::SharedString::from(a));
                }
            }
            Some(gpui::SharedString::from(fam.name.clone()))
        };
        let mut items: Vec<rw::Sample> = Vec::new();
        let mut looks: Vec<rw::SampleLook> = Vec::new();
        // A Markdown or HTML document offers the kinds of paragraph its format writes, the same
        // as its panel (DESIGN, "Markdown の文書では、Markdown に書けるものだけを出す")
        if self.is_marked_doc() {
            let kinds: [(crate::mdpanel::MdKind, String, &str); 9] = [
                (crate::mdpanel::MdKind::Normal, ui::t!("normal").to_string(), "本文"),
                (crate::mdpanel::MdKind::Heading(1), ui::t!("md_h1").to_string(), "見出し1"),
                (crate::mdpanel::MdKind::Heading(2), ui::t!("md_h2").to_string(), "見出し2"),
                (crate::mdpanel::MdKind::Heading(3), ui::t!("md_h3").to_string(), "見出し3"),
                (crate::mdpanel::MdKind::Heading(4), ui::t!("md_h4").to_string(), "見出し4"),
                (crate::mdpanel::MdKind::Heading(5), ui::t!("md_h5").to_string(), "見出し5"),
                (crate::mdpanel::MdKind::Heading(6), ui::t!("md_h6").to_string(), "見出し6"),
                (crate::mdpanel::MdKind::Quote, ui::t!("md_quote").to_string(), "引用"),
                (crate::mdpanel::MdKind::Code, ui::t!("md_code_block").to_string(), "コードブロック"),
            ];
            for (k, label, key) in kinds {
                let def = th.style(key);
                items.push(rw::Sample {
                    id: k.id().into(),
                    label: label.into(),
                    bg: sample_bg,
                    fg: fit(def.and_then(|d| d.color.as_deref()).and_then(hex)),
                    size: def.and_then(|d| d.size_pt).unwrap_or(11.0) * 4.0 / 3.0,
                    bold: def.map(|d| d.bold).unwrap_or(false),
                    border: None,
                });
                looks.push(rw::SampleLook {
                    italic: def.map(|d| d.italic).unwrap_or(false),
                    underline: false,
                    font: def.and_then(|d| d.font.clone()).and_then(|f| installed(&f, false)),
                });
            }
            return (items, looks);
        }
        let all_styles = || self.doc.styles.iter().chain(self.doc.styles_new.iter());
        let find_doc = |names: &[&str]| all_styles().find(|s| s.kind == "paragraph" && names.contains(&s.name.to_lowercase().as_str()));
        // Euro-Office's order and names: Normal, No Spacing, Heading 1-9, Title, Subtitle, Quote,
        // Intense Quote, List Paragraph. Each is drawn with the look the document gives the
        // style (its chain of base styles), else the look of this program's template. The
        // label is the built-in name in the language of the screen (`txtStyle_*` of the editor).
        // (id, English names in a document, label, template key)
        let canon: Vec<(String, Vec<&str>, String, &str)> = vec![
            ("r0".into(), vec!["normal", "standard"], ui::t!("eo_st_normal").to_string(), "本文"),
            ("n:行間詰め".into(), vec!["no spacing"], ui::t!("eo_st_nospacing").to_string(), "行間詰め"),
            ("r1".into(), vec!["heading 1"], ui::t!("eo_st_h1").to_string(), "見出し1"),
            ("r2".into(), vec!["heading 2"], ui::t!("eo_st_h2").to_string(), "見出し2"),
            ("r3".into(), vec!["heading 3"], ui::t!("eo_st_h3").to_string(), "見出し3"),
            ("r4".into(), vec!["heading 4"], ui::t!("eo_st_h4").to_string(), "見出し4"),
            ("r5".into(), vec!["heading 5"], ui::t!("eo_st_h5").to_string(), "見出し5"),
            ("n:h6".into(), vec!["heading 6"], ui::t!("eo_st_h6").to_string(), ""),
            ("n:h7".into(), vec!["heading 7"], ui::t!("eo_st_h7").to_string(), ""),
            ("n:h8".into(), vec!["heading 8"], ui::t!("eo_st_h8").to_string(), ""),
            ("n:h9".into(), vec!["heading 9"], ui::t!("eo_st_h9").to_string(), ""),
            ("rt".into(), vec!["title"], ui::t!("eo_st_title").to_string(), "表題"),
            ("n:副題".into(), vec!["subtitle"], ui::t!("eo_st_subtitle").to_string(), "副題"),
            ("rq".into(), vec!["quote"], ui::t!("eo_st_quote").to_string(), "引用"),
            ("n:明確な引用".into(), vec!["intense quote"], ui::t!("eo_st_intense").to_string(), "明確な引用"),
            ("n:リスト段落".into(), vec!["list paragraph"], ui::t!("eo_st_listpara").to_string(), "リスト段落"),
        ];
        let mut taken: Vec<String> = Vec::new();
        for (id, names, label, key) in canon {
            let doc_st = find_doc(&names);
            // A style outside the six of the ids above that the document does not have is not shown
            let is_r = id.starts_with('r');
            let is_extra = matches!(id.as_str(), "n:h6" | "n:h7" | "n:h8" | "n:h9");
            if is_extra && doc_st.is_none() {
                continue;
            }
            // The document's style that is not in the quick style list gives way to the default
            if !is_r && !is_extra && doc_st.is_some_and(|s| !s.quick_style) {
                continue;
            }
            let id = match (doc_st, is_r) {
                (Some(s), false) => format!("n:{}", s.id),
                _ => id,
            };
            if let Some(s) = doc_st {
                taken.push(s.id.clone());
            }
            let chain = doc_st.and_then(|s| self.doc.style_chain(&s.id));
            let def = th.style(key);
            let (color, size, bold, italic, underline, font) = match &chain {
                Some((lk, _)) if lk.color.is_some() || lk.size_pt.is_some() || lk.bold.is_some() || lk.italic.is_some() || doc_st.is_some() && def.is_none() => (
                    fit(lk.color.as_deref().and_then(hex)),
                    lk.size_pt.unwrap_or(11.0),
                    lk.bold.unwrap_or(false),
                    lk.italic.unwrap_or(false),
                    lk.underline.unwrap_or(false),
                    lk.font.clone(),
                ),
                _ => (
                    fit(def.and_then(|d| d.color.as_deref()).and_then(hex)),
                    def.and_then(|d| d.size_pt).unwrap_or(11.0),
                    def.map(|d| d.bold).unwrap_or(false),
                    def.map(|d| d.italic).unwrap_or(false),
                    def.map(|d| d.underline).unwrap_or(false),
                    def.and_then(|d| d.font.clone()),
                ),
            };
            items.push(rw::Sample { id: id.into(), label: label.into(), bg: sample_bg, fg: color, size: size * 4.0 / 3.0, bold, border: None });
            looks.push(rw::SampleLook { italic, underline, font: font.and_then(|f| installed(&f, bold)) });
        }
        // The document's own styles follow, in the document's order
        for st in all_styles() {
            if st.kind != "paragraph" || st.hidden || !st.quick_style || st.default || taken.contains(&st.id) {
                continue;
            }
            if items.iter().any(|i: &rw::Sample| i.id == format!("n:{}", st.id)) {
                continue;
            }
            let Some((lk, _)) = self.doc.style_chain(&st.id) else { continue };
            items.push(rw::Sample {
                id: format!("n:{}", st.id).into(),
                label: st.name.clone().into(),
                bg: sample_bg,
                fg: fit(lk.color.as_deref().and_then(hex)),
                size: lk.size_pt.unwrap_or(11.0) * 4.0 / 3.0,
                bold: lk.bold.unwrap_or(false),
                border: None,
            });
            looks.push(rw::SampleLook { italic: lk.italic.unwrap_or(false), underline: lk.underline.unwrap_or(false), font: lk.font.clone().and_then(|f| installed(&f, lk.bold.unwrap_or(false))) });
        }
        (items, looks)
    }

    /// The id (see [`Self::style_samples`]) of the style the paragraph at the caret has
    pub(crate) fn style_now(&self) -> String {
        if self.is_marked_doc() {
            return self.md_kind_id_now().into();
        }
        let Some(p) = self.scope_paras().first().map(|p| (*p).clone()).or_else(|| self.rp_para()) else { return "r0".into() };
        match p.style {
            typeset::ParaStyle::Heading(n) if n <= 5 => return format!("r{n}"),
            typeset::ParaStyle::Title => return "rt".into(),
            typeset::ParaStyle::Quote => return "rq".into(),
            _ => {}
        }
        match p.style_id {
            Some(id) => format!("n:{id}"),
            None => "r0".into(),
        }
    }

    /// Builds one group: the elements side by side with the group's divider after it
    fn rb_group(&self, cells: &Grp, dlg_open: bool, gallery_cols: usize, last: bool, ch: &ui::theme::Chrome, cx: &mut Context<Self>) -> Option<rw::Entry> {
        let us = self.ui_scale;
        // The parts move to the more panel one by one (Euro-Office's Mixtbar), except a stack of
        // small buttons and the gallery, which take their group with them
        let mut parts: Vec<rw::Part> = Vec::new();
        let mut any = false;
        for cell in cells {
            match cell {
                Cell::Large(id, ja) => {
                    if let Some((el, w)) = self.rb_large(id, ja, dlg_open, ch, cx) {
                        parts.push(rw::Part { el: gpui::IntoElement::into_any_element(el), width: w + us * rw::BTN_GAP, fixed: false });
                        any = true;
                    }
                }
                Cell::Rows(rows) => {
                    let mut col = div().flex().flex_col().gap(px(us * rw::ROW_GAP));
                    let mut wmax = 0.0f32;
                    let mut n = 0;
                    for r in rows {
                        let mut line = div().flex().flex_row().items_center().gap(px(us * rw::BTN_GAP));
                        let mut lw = 0.0;
                        let mut k = 0;
                        for sm in r {
                            if let Some((el, w)) = self.rb_small(*sm, dlg_open, ch, cx) {
                                line = line.child(el);
                                lw += w + us * rw::BTN_GAP;
                                k += 1;
                            }
                        }
                        if k > 0 {
                            col = col.child(line);
                            wmax = wmax.max(lw);
                            n += 1;
                        }
                    }
                    if n > 0 {
                        // A stack of one or two rows is centred in the group's height
                        parts.push(rw::Part { el: col.justify_center().into_any_element(), width: wmax, fixed: true });
                        any = true;
                    }
                }
                Cell::Gallery => {
                    let shape = rw::GalleryShape { cols: gallery_cols, rows: 1, item_w: 108.0, item_h: 46.0, panel_cols: 7, thumb: true };
                    let (samples, looks) = self.style_samples(ch);
                    // Register every face of the thumbnails' fonts so bold and italic find theirs
                    {
                        let mut done = self.thumb_fonts.borrow_mut();
                        let mut add = Vec::new();
                        for name in looks.iter().filter_map(|l| l.font.as_ref()) {
                            for f in typeset::font::faces(name) {
                                let key = format!("{}#{}", f.path.display(), f.index);
                                if done.insert(key) {
                                    if let Ok(b) = typeset::font::load(f) {
                                        add.push(std::borrow::Cow::Owned(b));
                                    }
                                }
                            }
                        }
                        if !add.is_empty() {
                            let _ = cx.text_system().add_fonts(add);
                        }
                    }
                    let w = us * (shape.item_w * shape.cols as f32 + 2.0 * (shape.cols as f32 - 1.0) + 2.0 + 16.0);
                    let sel = self.style_now();
                    let el = rw::gallery_looks(
                        "rb-styles",
                        &samples,
                        &looks,
                        Some(&sel),
                        shape,
                        self.gallery_open,
                        ch,
                        us,
                        cx,
                        |v: &mut Writer, id, _cx| {
                            v.gallery_open = false;
                            if id.starts_with("mdp-") {
                                v.press_md_kind(id);
                                return;
                            }
                            match id {
                                "rt" => v.wear_para_style("表題"),
                                "rq" => v.wear_para_style("引用"),
                                _ => match id.strip_prefix("r").and_then(|n| n.parse::<u8>().ok()) {
                                    Some(n) => v.set_para_style(n),
                                    None => {
                                        if let Some(n) = id.strip_prefix("n:") {
                                            v.wear_para_style(n)
                                        }
                                    }
                                },
                            }
                        },
                        |v: &mut Writer, open, _cx| v.gallery_open = open,
                    );
                    parts.push(rw::Part { el: gpui::IntoElement::into_any_element(el), width: w + us * 2.0, fixed: true });
                    any = true;
                }
            }
        }
        if !any {
            return None;
        }
        let gap_w = if last { 0.0 } else { us * (2.0 * rw::GROUP_PAD + 1.0) };
        Some(rw::Entry::Split(rw::Parts {
            parts,
            gap: (!last).then(|| rw::group_gap(ch, us).into_any_element()),
            gap_w,
            spacing: us * rw::BTN_GAP,
        }))
    }

    /// A group that Euro-Office does not have (the cell alignment buttons): it gives way to the
    /// more panel before the styles gallery gets narrower
    fn is_low_group(g: &Grp) -> bool {
        g.iter().any(|c| matches!(c, Cell::Rows(r) if r.iter().flatten().any(|b| matches!(b, Sm::Btn("fillparag", _)))))
    }

    /// The groups of the Home tab, in Euro-Office's order: clipboard, font, paragraph, the styles
    /// gallery, and Replace and Select all at the end. What this program adds follows the
    /// paragraph group.
    fn home_groups() -> Vec<Grp> {
        use Sm::*;
        let b = |id| Btn(id, false);
        vec![
            vec![Cell::Rows(vec![vec![b("copy"), b("cut")], vec![b("paste"), b("copystyle")]])],
            vec![Cell::Rows(vec![
                vec![Font, Size, b("incfont"), b("decfont"), b("changecase")],
                vec![b("bold"), b("italic"), b("underline"), b("strikeout"), b("superscript"), b("subscript"), b("highlight"), b("fontcolor"), b("clearstyle")],
            ])],
            vec![Cell::Rows(vec![
                vec![b("markers"), b("numbering"), b("multilevels"), b("decoffset"), b("incoffset"), b("linespace"), b("direction")],
                vec![b("align-left"), b("align-center"), b("align-right"), b("align-just"), b("hidenchars"), b("paracolor"), b("borders")],
            ])],
            // Cell buttons: they act inside a table and are grey outside
            vec![Cell::Rows(vec![vec![b("top"), b("middle"), b("bottom"), b("ruby"), b("ai-furigana")], vec![b("fillparag"), b("align-dist")]])],
            vec![Cell::Gallery],
            vec![Cell::Rows(vec![vec![b("replace")], vec![b("selectall")]])],
        ]
    }

    /// The ribbon of the tab that is open, as the card for the ribbon row
    pub(crate) fn ribbon_card(&mut self, groups: Vec<Grp>, user: Vec<&'static ribbon::Cmd>, available: f32, dlg_open: bool, ch: &ui::theme::Chrome, cx: &mut Context<Self>) -> gpui::Div {
        let us = self.ui_scale;
        let out = rw::build_fitting(available, || {
            // The gallery takes what the other groups leave, three to six samples wide
            let mut cols = 3;
            if groups.iter().any(|g| g.iter().any(|c| matches!(c, Cell::Gallery))) {
                // What the other groups need, with or without the groups Euro-Office does not
                // have: those give way to the panel before the gallery gets narrower than two
                // samples, and then the gallery goes on shrinking down to one sample
                let mut width_of = |skip_low: bool| -> f32 {
                    groups
                        .iter()
                        .filter(|g| !g.iter().any(|c| matches!(c, Cell::Gallery)))
                        .filter(|g| !(skip_low && Self::is_low_group(g)))
                        .filter_map(|g| self.rb_group(g, dlg_open, 3, false, ch, cx))
                        .map(|g| rw::Wide::wide(&g))
                        .sum()
                };
                let fit = |others: f32| (available - others - us * (2.0 * rw::GROUP_PAD + 1.0) - rw::MORE_W * us) / (us * 110.0);
                let all = fit(width_of(false)) as usize;
                cols = if all >= 2 { all.min(7) } else { (fit(width_of(true)) as usize).clamp(1, 7) };
                // The pass counts the large buttons again from the first one
                rw::compact_restart();
            }
            let total = groups.len();
            let mut out: Vec<rw::Entry> = Vec::new();
            for (i, g) in groups.iter().enumerate() {
                if let Some(g) = self.rb_group(g, dlg_open, cols, i + 1 == total && user.is_empty(), ch, cx) {
                    out.push(g);
                }
            }
            // Buttons the user's settings file adds follow the built-in ones
            if !user.is_empty() {
                let mut row = div().flex().flex_row().items_center().gap(px(us * rw::BTN_GAP));
                let mut w = 0.0;
                for cmd in &user {
                    let id = cmd.id;
                    w += rw::small_width(false, Some(cmd.label), false, us) + us * rw::BTN_GAP;
                    row = row.child(rw::small_button(format!("rb-user-{id}"), None, Some(cmd.label), false, rw::State { on: false, disabled: dlg_open }, ch, us, cx, move |v: &mut Writer, cx| v.run_from_ribbon(id, cx)));
                }
                out.push(rw::Entry::Whole(rw::Group { el: row.into_any_element(), width: w }));
            }
            out
        });
        // The groups Euro-Office does not have (cell alignment) give way before the gallery
        let low: Vec<usize> = groups.iter().enumerate().filter(|(_, g)| Self::is_low_group(g)).map(|(i, _)| i).collect();
        rw::card_entries("rb-card", out, &low, available, self.more_open, ch, us, cx, |v: &mut Writer, open, _cx| v.more_open = open)
    }

    /// The groups of the tab `name`, `None` for a tab this ribbon does not lay out
    pub(crate) fn tab_groups(name: &str) -> Option<Vec<Grp>> {
        let t: &[LItem] = match name {
            "Home" => return Some(Self::home_groups()),
            "Insert" => INSERT,
            "Draw" => DRAW,
            "Layout" => LAYOUT,
            "References" => REFS,
            "Forms" => FORMS,
            "Collaboration" => COLLAB,
            "Protection" => PROT,
            "View" => VIEW,
            _ => return None,
        };
        let mut g = from_table(t);
        g.insert(0, Self::clipboard_group());
        Some(g)
    }

    /// The group at the left of every tab of Euro-Office: copy, cut, paste and copy style
    fn clipboard_group() -> Grp {
        use Sm::*;
        let b = |id| Btn(id, false);
        vec![Cell::Rows(vec![vec![b("copy"), b("cut")], vec![b("paste"), b("copystyle")]])]
    }
}

type LItem = (&'static str, Option<&'static str>);

// The tabs follow Euro-Office's document editor (its Toolbar.template and the real program).
// The captions are Euro-Office's own full ones; a large button wraps its caption onto two lines.
const INSERT: &[LItem] = &[
    ("blankpage", Some("空白ページ")), ("pagebreak", Some("区切り")),
    ("‖", None), ("instable", Some("表")),
    ("‖", None), ("insimage", Some("画像")), ("insshape", Some("図形")),
    ("inschart", Some("グラフ")),
    ("‖", None), ("co-addcomment", Some("コメント")), ("inshyperlink", Some("リンク")),
    // Header & Footer is one button with a menu, as in Euro-Office
    ("‖", None), ("hf-menu", Some("ヘッダー/フッター")), ("pagenum", Some("ページ番号")),
    ("‖", None), ("instext", Some("テキストボックス")),
    ("dropcap", Some("ドロップキャップ")), ("datetime", Some("日付＆時刻")),
    ("text-from-file", Some("ファイルからのテキスト")),
    ("‖", None), ("insequation", Some("方程式")), ("inssymbol", Some("記号")),
    ("‖", None), ("controls", Some("コンテンツコントロール")),
];
const DRAW: &[LItem] = &[
    ("draw-select", Some("選択")), ("‖", None),
    ("pen", Some("ペン")), ("highlighter", Some("蛍光ペン")), ("eraser", Some("消しゴム")),
];
const LAYOUT: &[LItem] = &[
    ("pagemargins", Some("余白")), ("pageorient", Some("印刷の向き")), ("pagesize", Some("サイズ")),
    ("columns", Some("列")), ("pagebreak", Some("区切り")), ("line-numbers", Some("行番号")),
    ("hyphenation", Some("ハイフン")),
    // The boxes of the indents and of the spacing of the paragraph
    ("‖", None), ("[", None), ("#il", None), ("#ir", None), ("]", None),
    ("[", None), ("#sb", None), ("#sa", None), ("]", None),
    ("‖", None), ("img-wrapping", Some("折り返し")), ("img-movefrwd", Some("前面ヘ移動")), ("img-movebkwd", Some("背面ヘ移動")),
    ("img-align", Some("整列")), ("img-group", Some("グループ")), ("shapes-merge", Some("図形を結合")),
    ("‖", None), ("watermark", Some("透かし")), ("pagecolor", Some("ページ色")),
    ("‖", None), ("colorschemas", Some("色")),
];
const REFS: &[LItem] = &[
    ("toc", Some("目次")), ("[", None), ("+add-text", None), ("+toc-update", None), ("]", None),
    ("‖", None), ("footnote", Some("脚注")),
    ("‖", None), ("inshyperlink", Some("リンク")), ("bookmarks", Some("ブックマーク")),
    ("‖", None), ("caption", Some("キャプション")), ("crossref", Some("相互参照")),
    ("‖", None), ("[", None), ("+tof", None), ("+tof-update", None), ("]", None),
];
const FORMS: &[LItem] = &[
    ("form-text", None), ("form-combo", None), ("form-dropdown", None), ("form-checkbox", None),
    ("form-radio", None), ("form-image", None), ("form-email", None), ("form-phone", None),
    ("form-complex", None), ("form-signature", None), ("‖", None), ("form-name", Some("name")),
];
// Euro-Office's order: comments, then the review buttons. What this program adds (co-editing
// mode, chat, version history) follows.
const COLLAB: &[LItem] = &[
    ("co-addcomment", Some("コメントを追加")), ("co-delcomment", Some("削除")),
    ("co-showcomment", Some("コメントを表示")), ("‖", None),
    ("track-changes", Some("変更履歴")), ("review-view", Some("表示モード")),
    ("review-prev", Some("前回の")), ("review-next", Some("次へ")),
    ("review-accept", Some("承認")), ("review-reject", Some("拒否する")),
    ("‖", None), ("coauth-mode", Some("co_editing_mode")), ("co-chat", Some("chat")),
    ("co-history", Some("version_history")),
];
// The button that encrypts is not here (the writer saves adoc, not a zip)
const PROT: &[LItem] = &[("prot-sign", Some("署名")), ("‖", None), ("prot-doc", Some("文書を保護する"))];
// Navigation, the zoom buttons, the theme, the check boxes and the macro group (ViewTab.js)
const VIEW: &[LItem] = &[
    ("nav", Some("見出し")), ("‖", None),
    ("[", None), ("#zoom", None), ("#zoomcap", None), ("]", None),
    ("[", None), ("+fit-page", None), ("+fit-width", None), ("]", None),
    ("[", None), ("+zoom100", None), ("+multipage", None), ("]", None),
    ("‖", None), ("darkmode", Some("インターフェイスのテーマ")),
    ("‖", None), ("[", None), ("?show-toolbar", None), ("?show-statusbar", None), ("]", None),
    ("[", None), ("?show-left", None), ("?show-right", None), ("]", None),
    ("[", None), ("?ruler", None), ("]", None),
    // Buttons of this program that Euro-Office does not have
    ("‖", None), ("[", None), ("ui-bigger", None), ("ui-smaller", None), ("]", None),
    ("terminal", Some("ターミナル")),
    ("code-view", Some("コードとページ")),
    ("‖", None), ("macros", Some("マクロ")), ("[", None), ("+macros-record", None), ("+macros-pause", None), ("]", None),
];

const CM_PT: f32 = 72.0 / 2.54;
const CM_TW: f32 = 1440.0 / 2.54;

impl Writer {
    /// The name of the contextual tab
    pub(crate) fn hf_tab_name() -> &'static str {
        ui::t!("hf_tab_name")
    }

    /// One control of the Header & Footer tab with the width it takes
    fn rb_hf(&self, kind: &'static str, dlg_open: bool, ch: &ui::theme::Chrome, cx: &mut Context<Self>) -> (AnyElement, f32) {
        let us = self.ui_scale;
        match kind {
            "first" | "oddeven" => {
                let (label, on) = if kind == "first" {
                    (ui::t!("hf_diff_first"), self.hf_flags_here().0)
                } else {
                    (ui::t!("hf_diff_odd_even"), self.hf_flags_here().1)
                };
                let w = us * (24.0 + rw::text_width(label, rw::TEXT)) + 16.0;
                let el = rw::check_box(format!("rb-hf-{kind}"), label, on, dlg_open, ch, us, cx, move |v: &mut Writer, _on, _cx| v.hf_flag(kind)).pr(px(us * 8.0));
                (el.into_any_element(), w)
            }
            "top" | "bottom" => {
                let (label, mm) = if kind == "top" {
                    (ui::t!("hf_header_top"), self.pg.header_mm)
                } else {
                    (ui::t!("hf_footer_bottom"), self.pg.footer_mm)
                };
                let spin = ui::controls::spinner(format!("rb-hf-{kind}"), format!("{:.2} {}", mm / 10.0, ui::t!("rp_cm")), false, ch, us, cx, move |v: &mut Writer, up, _cx| v.hf_distance(kind == "top", if up { 1.0 } else { -1.0 }));
                let w = us * (rw::text_width(label, rw::TEXT) + 8.0 + 84.0);
                let el = div().flex().flex_row().items_center().gap(px(us * 8.0)).text_size(px(us * rw::TEXT)).text_color(ch.text)
                    .child(div().whitespace_nowrap().child(label))
                    .child(div().w(px(us * 76.0)).child(spin));
                (el.into_any_element(), w)
            }
            _ => {
                // Close
                let label = ui::t!("hf_close");
                let w = rw::large_width(label, us);
                let el = rw::large_button("rb-hf-close", "btn-close-tab", label, false, rw::State { on: false, disabled: dlg_open }, w, ch, us, cx, |v: &mut Writer, _cx| v.hf_close());
                (el.into_any_element(), w)
            }
        }
    }

    /// The groups of the Header & Footer tab
    pub(crate) fn hf_groups() -> Vec<Grp> {
        use Sm::*;
        vec![
            Self::clipboard_group(),
            vec![Cell::Large("hf-menu", "ヘッダー/フッター")],
            vec![Cell::Large("pagenum", "ページ番号"), Cell::Large("numpages", "ページ数"), Cell::Large("datetime", "日付＆時刻")],
            vec![Cell::Rows(vec![vec![Hf("top")], vec![Hf("bottom")]])],
            vec![Cell::Rows(vec![vec![Hf("oddeven")], vec![Hf("first")]])],
            vec![Cell::Rows(vec![vec![Hf("close")]])],
        ]
    }

    /// The section whose header is edited, by its key in `Document::sect_hf`; `None` is the last one
    fn hf_section(&self) -> Option<usize> {
        self.hf_open().and(self.hf_slot.0)
    }

    /// Whether the section has its own first page, and the document its own even pages
    pub(crate) fn hf_flags_here(&self) -> (bool, bool) {
        match self.hf_section().and_then(|k| self.doc.sect_hf.get(&k)) {
            Some(s) => (s.title_pg, s.even_odd),
            None => (self.doc.title_pg, self.doc.even_odd),
        }
    }

    /// Different first page / different odd and even pages, on or off
    pub(crate) fn hf_flag(&mut self, kind: &str) {
        self.checkpoint(false);
        self.flush_target();
        let (first, odd) = self.hf_flags_here();
        if kind == "first" {
            // `w:titlePg` belongs to a section
            match self.hf_section().and_then(|k| self.doc.sect_hf.get_mut(&k)) {
                Some(s) => s.title_pg = !first,
                None => self.doc.title_pg = !first,
            }
        } else {
            // `w:evenAndOddHeaders` belongs to the document
            self.doc.even_odd = !odd;
            for s in self.doc.sect_hf.values_mut() {
                s.even_odd = !odd;
            }
        }
        self.dirty = true;
        self.relayout_keep();
        self.hf_follow_page();
        self.refresh_hf_boxes();
    }

    /// Moves the distance of the header from the top, or of the footer from the bottom, by `mm`
    fn hf_distance(&mut self, header: bool, mm: f32) {
        self.set_page(move |p| {
            if header {
                p.header_mm = (p.header_mm + mm).max(0.0);
            } else {
                p.footer_mm = (p.footer_mm + mm).max(0.0);
            }
        });
        self.refresh_hf_boxes();
    }

    /// The label and the value (cm) of a box of the Layout tab for the paragraph at the caret
    fn layout_spin_value(&self, id: &str) -> (&'static str, f32) {
        let p = self.rp_para().unwrap_or_default();
        match id {
            "il" => (ui::t!("lay_ind_left"), self.rp_indent_eff(&p).0 / CM_TW),
            "ir" => (ui::t!("lay_ind_right"), self.rp_indent_eff(&p).1 / CM_TW),
            "sb" => (ui::t!("lay_space_before"), self.rp_space_eff(&p).0 / CM_PT),
            _ => (ui::t!("lay_space_after"), self.rp_space_eff(&p).1 / CM_PT),
        }
    }

    /// One step (0.1 cm) of a box of the Layout tab on the paragraphs of the selection
    fn layout_spin(&mut self, id: &str, up: bool) {
        let (_, now) = self.layout_spin_value(id);
        let v = (((now + if up { 0.1 } else { -0.1 }) * 10.0).round() / 10.0).max(0.0);
        match id {
            "il" => self.para(move |p| {
                p.left_twips = (v * CM_TW).round() as i32;
                p.state_indent(&[0]);
                if p.list == ListKind::None {
                    p.indent = 0;
                }
            }),
            "ir" => self.para(move |p| {
                p.right_twips = (v * CM_TW).round() as i32;
                p.state_indent(&[1]);
            }),
            "sb" => self.para(move |p| {
                p.space_before_pt = v * CM_PT;
                p.before_itta = true;
                p.auto_before = Some(false);
            }),
            _ => self.para(move |p| {
                p.space_after_pt = v * CM_PT;
                p.after_itta = true;
                p.auto_after = Some(false);
            }),
        }
    }

    /// Removes the header or the footer (Euro-Office's "Remove header" / "Remove footer"): the part is
    /// opened if it is not the one being edited, emptied, and the editing ends
    pub(crate) fn hf_remove_part(&mut self, footer: bool) {
        if self.hf_open() != Some(footer) {
            self.open_hf(footer);
        }
        if self.hf_open() != Some(footer) {
            return;
        }
        self.checkpoint(false);
        // The whole part goes, its tables and drawings too, whichever cell the caret is in
        // (Euro-Office: CDocument.RemoveHdrFtr)
        let (key, which) = self.hf_slot;
        let old = self.doc.hf_part_mut(key, which, footer);
        let empty = typeset::HeadFoot { paragraphs: vec![typeset::Paragraph::default()], part: old.part.take(), ..Default::default() };
        *old = empty.clone();
        self.doc.share_hf(key, which, footer);
        *self.hf_moto.hf_part_mut(key, which, footer) = empty;
        self.hf_moto.share_hf(key, which, footer);
        self.hf_load((key, which), None);
        self.dirty = true;
        self.lay();
        self.hf_close();
    }

    /// Ends the editing of the header or the footer
    fn hf_close(&mut self) {
        self.hf_edit = None;
        self.refresh_hf_boxes();
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[gpui::test]
    fn the_header_footer_tab_controls_change_the_document(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.ed = Editor::new("text");
            this.relayout();
            let (first, odd) = (this.doc.title_pg, this.doc.even_odd);
            this.hf_flag("first");
            this.hf_flag("oddeven");
            assert_eq!(this.doc.title_pg, !first);
            assert_eq!(this.doc.even_odd, !odd);
            // The Layout tab's boxes step the paragraph's indent and spacing by 0.1 cm
            this.layout_spin("il", true);
            this.layout_spin("il", true);
            assert!((this.layout_spin_value("il").1 - 0.2).abs() < 0.01);
            this.layout_spin("sa", true);
            assert!((this.layout_spin_value("sa").1 - 0.1).abs() < 0.01);
            this.layout_spin("il", false);
            this.layout_spin("il", false);
            this.layout_spin("il", false);
            assert_eq!(this.layout_spin_value("il").1, 0.0, "not below zero");
            let top = this.pg.header_mm;
            this.hf_distance(true, 1.0);
            assert!((this.pg.header_mm - (top + 1.0)).abs() < 0.01, "{} -> {}", top, this.pg.header_mm);
            this.hf_edit = Some(false);
            this.hf_ed = Editor::new("page");
            this.hf_remove_part(false);
            assert_eq!(this.hf_ed.text(), "");
            assert!(this.hf_edit.is_none());
        });
    }
}

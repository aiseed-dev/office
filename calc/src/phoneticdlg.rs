//! The Phonetic Settings window (Excel's dialog of that name; Euro-Office and Collabora Office
//! have none). The Phonetic page chooses the kind of characters the guide is shown in and where
//! it stands over the text. The Font page chooses the guide's font, style, size and colour. The
//! settings go to the text cells of the selection (`phoneticPr`, ECMA-376 18.4.3), in one step
//! for Undo.

use crate::form::{header, list_box, Form, FormData};
use crate::*;
use book::{GuideAlign, GuideFont, PhoneticLook, PhoneticType};
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

/// Rows of the three lists of the Font page
const ROWS: usize = 6;
const ROW_H: f32 = 22.0;
/// The sizes the list offers (points)
const SIZES: [f32; 16] = [4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 36.0];

pub(crate) struct PhoneticDlg {
    /// 0 the Phonetic page, 1 the Font page
    pub(crate) tab: u8,
    pub(crate) kind: PhoneticType,
    pub(crate) align: GuideAlign,
    pub(crate) font_name: String,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) size_pt: f32,
    /// `RRGGBB`; `None` is Automatic (the colour of the text)
    pub(crate) color: Option<String>,
    /// The font was changed in the window. Until then the cells keep the font they have.
    pub(crate) font_touched: bool,
    /// The text cells of the selection
    pub(crate) cells: Vec<Pos>,
    /// The first rows shown in the font name list and in the size list
    pub(crate) name_top: usize,
    pub(crate) size_top: usize,
    names: Vec<String>,
}

/// The size the guide has when the settings give none: 0.6 of the text, in steps of half a point
fn default_size(text_pt: f32) -> f32 {
    (text_pt * book::GUIDE_SCALE * 2.0).round() / 2.0
}

impl PhoneticDlg {
    /// The settings of the window as the cells get them
    fn look(&self, own: Option<&PhoneticLook>) -> PhoneticLook {
        let font = if self.font_touched {
            Some(GuideFont {
                name: Some(self.font_name.clone()),
                size_pt: Some(self.size_pt),
                bold: self.bold,
                italic: self.italic,
                color: self.color.clone(),
            })
        } else {
            own.and_then(|l| l.font.clone())
        };
        PhoneticLook {
            kind: self.kind,
            align: self.align,
            font,
            font_id: if self.font_touched { None } else { own.and_then(|l| l.font_id) },
        }
    }

    fn style_index(&self) -> usize {
        match (self.bold, self.italic) {
            (false, false) => 0,
            (false, true) => 1,
            (true, false) => 2,
            (true, true) => 3,
        }
    }
}

impl Calc {
    /// "Phonetic Settings...": opens the window for the text cells of the selection. The window
    /// starts from the settings of the active cell (or of the first cell).
    pub(crate) fn open_phonetic_dlg(&mut self) {
        self.commit();
        self.close_menus();
        if self.part_ro() || self.sel_locked() {
            self.status = Self::protected_msg().into();
            return;
        }
        if self.is_large() {
            self.status = ui::t!("not_available_large_table").into();
            return;
        }
        let cells: Vec<Pos> = self.text_cells_in_selection().into_iter().map(|(p, _)| p).collect();
        if cells.is_empty() {
            self.status = ui::t!("phonetic_no_text").into();
            return;
        }
        let at = if cells.contains(&self.cursor) { self.cursor } else { cells[0] };
        let sh = self.sheet();
        let look = book::phonetic_look_of(sh, at);
        let cell = sh.get(at);
        let text_pt = cell.and_then(|c| c.fmt.size_c).map_or(11.0, |c| c as f32 / 100.0);
        let cell_font = cell.and_then(|c| self.eff_font(&c.fmt)).unwrap_or_else(|| "Noto Sans JP".to_string());
        let g = look.font.clone().unwrap_or_default();
        let mut names: Vec<String> = typeset::font::list().iter().map(|f| f.name.clone()).collect();
        names.sort();
        names.dedup();
        let font_name = g.name.clone().unwrap_or(cell_font);
        let name_top = names.iter().position(|n| *n == font_name).unwrap_or(0).saturating_sub(ROWS / 2);
        let size_pt = g.size_pt.unwrap_or_else(|| default_size(text_pt));
        // The size list starts near the size the guide has
        let size_top = SIZES.iter().position(|s| *s >= size_pt).unwrap_or(0).saturating_sub(ROWS / 2).min(SIZES.len() - ROWS);
        let d = PhoneticDlg {
            tab: 0,
            kind: look.kind,
            align: look.align,
            font_name,
            bold: g.bold,
            italic: g.italic,
            size_pt,
            color: g.color,
            font_touched: false,
            cells,
            name_top,
            size_top,
            names,
        };
        self.form = Some(Form { eds: vec![Editor::new("")], focus: 0, data: FormData::Phonetic(d) });
    }

    /// OK: the settings go to the cells, in one step for Undo.
    pub(crate) fn phonetic_dlg_ok(&mut self, d: PhoneticDlg) {
        if d.cells.is_empty() {
            return;
        }
        self.checkpoint();
        let sh = self.sheet_mut();
        for p in &d.cells {
            sh.regrow_for_guide(*p, |sh| {
                let own = sh.phonetic_look.get(p).cloned();
                sh.phonetic_look.insert(*p, d.look(own.as_ref()));
            });
        }
        self.dirty = true;
        self.status = ui::tf!("phonetic_settings_applied", d.cells.len()).into();
    }

    pub(crate) fn phonetic_dlg_view(&self, d: &PhoneticDlg, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let radio = |id: String, text: &'static str, on: bool, pick: fn(&mut PhoneticDlg), cx: &mut Context<Self>| {
            div().id(SharedString::from(id)).flex().flex_row().items_center().gap(px(us * 6.0)).h(px(us * 24.0)).cursor_pointer()
                .text_size(px(us * 11.0)).text_color(ch.text)
                .child(ui::controls::radio(on, true, &ch, us))
                .child(text)
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() {
                        pick(d);
                    }
                    cx.notify();
                }))
        };
        let tab = |id: &'static str, text: &'static str, k: u8, cx: &mut Context<Self>| {
            let on = d.tab == k;
            div().id(id).h(px(us * 28.0)).px(px(us * 14.0)).flex().items_center().cursor_pointer()
                .text_size(px(us * 12.0))
                .text_color(if on { ch.text } else { ch.text2 })
                .border_b_2().border_color(if on { ch.accent } else { gpui::rgba(0) })
                .child(text)
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() {
                        d.tab = k;
                    }
                    cx.notify();
                }))
        };
        let tabs = div().flex().flex_row().border_b_1().border_color(ch.divider)
            .child(tab("phd-tab-0", ui::t!("phd_tab_phonetic"), 0, cx))
            .child(tab("phd-tab-1", ui::t!("phd_tab_font"), 1, cx));
        let page = if d.tab == 0 {
            let kinds: [(&'static str, &'static str, PhoneticType); 3] = [
                ("phd-k0", ui::t!("phd_hiragana"), PhoneticType::Hiragana),
                ("phd-k1", ui::t!("phd_full_katakana"), PhoneticType::FullKatakana),
                ("phd-k2", ui::t!("phd_half_katakana"), PhoneticType::HalfKatakana),
            ];
            let aligns: [(&'static str, &'static str, GuideAlign); 4] = [
                ("phd-a0", ui::t!("phd_align_general"), GuideAlign::NoControl),
                ("phd-a1", ui::t!("phd_align_left"), GuideAlign::Left),
                ("phd-a2", ui::t!("phd_align_center"), GuideAlign::Center),
                ("phd-a3", ui::t!("phd_align_distributed"), GuideAlign::Distributed),
            ];
            let mut kcol = div().flex_1().flex().flex_col().child(header(&ch, us, ui::t!("phd_type")));
            for (id, text, k) in kinds {
                let pick: fn(&mut PhoneticDlg) = match k {
                    PhoneticType::Hiragana => |d| d.kind = PhoneticType::Hiragana,
                    PhoneticType::HalfKatakana => |d| d.kind = PhoneticType::HalfKatakana,
                    _ => |d| d.kind = PhoneticType::FullKatakana,
                };
                kcol = kcol.child(radio(id.to_string(), text, d.kind == k, pick, cx));
            }
            let mut acol = div().flex_1().flex().flex_col().child(header(&ch, us, ui::t!("phd_align")));
            for (id, text, a) in aligns {
                let pick: fn(&mut PhoneticDlg) = match a {
                    GuideAlign::NoControl => |d| d.align = GuideAlign::NoControl,
                    GuideAlign::Left => |d| d.align = GuideAlign::Left,
                    GuideAlign::Center => |d| d.align = GuideAlign::Center,
                    GuideAlign::Distributed => |d| d.align = GuideAlign::Distributed,
                };
                acol = acol.child(radio(id.to_string(), text, d.align == a, pick, cx));
            }
            div().flex().flex_row().gap(px(us * 20.0)).pt(px(us * 6.0)).child(kcol).child(acol)
        } else {
            let col = |w: f32, title: &'static str, list: gpui::Stateful<gpui::Div>| {
                div().w(px(us * w)).flex().flex_col().gap(px(us * 4.0)).child(header(&ch, us, title)).child(list)
            };
            let name_list = list_box(&ch, us, "phd-names", &d.names, d.names.iter().position(|n| *n == d.font_name),
                d.name_top, ROWS, ROW_H, false, cx,
                |this, i| {
                    if let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() {
                        if let Some(n) = d.names.get(i) {
                            d.font_name = n.clone();
                            d.font_touched = true;
                        }
                    }
                },
                |this, down| {
                    if let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() {
                        let max = d.names.len().saturating_sub(ROWS);
                        d.name_top = if down { (d.name_top + 1).min(max) } else { d.name_top.saturating_sub(1) };
                    }
                });
            let styles: Vec<String> = [ui::t!("phd_style_regular"), ui::t!("phd_style_italic"), ui::t!("phd_style_bold"), ui::t!("phd_style_bold_italic")]
                .iter().map(|s| s.to_string()).collect();
            let style_list = list_box(&ch, us, "phd-styles", &styles, Some(d.style_index()), 0, ROWS, ROW_H, false, cx,
                |this, i| {
                    if let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() {
                        d.bold = i >= 2;
                        d.italic = i == 1 || i == 3;
                        d.font_touched = true;
                    }
                },
                |_, _| {});
            let sizes: Vec<String> = SIZES.iter().map(|s| ui::combo::size_label(*s)).collect();
            let size_list = list_box(&ch, us, "phd-sizes", &sizes, SIZES.iter().position(|s| (*s - d.size_pt).abs() < 0.01),
                d.size_top, ROWS, ROW_H, false, cx,
                |this, i| {
                    if let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() {
                        if let Some(s) = SIZES.get(i) {
                            d.size_pt = *s;
                            d.font_touched = true;
                        }
                    }
                },
                |this, down| {
                    if let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() {
                        let max = SIZES.len().saturating_sub(ROWS);
                        d.size_top = if down { (d.size_top + 1).min(max) } else { d.size_top.saturating_sub(1) };
                    }
                });
            // The colours: Automatic (the colour of the text) and the swatches of the palette
            let mut swatches = div().flex().flex_row().flex_wrap().gap(px(us * 4.0)).items_center();
            for (k, (_, label, hex)) in crate::util::font_colors().into_iter().enumerate() {
                let on = d.color.as_deref() == hex;
                let pick: Option<String> = hex.map(str::to_string);
                let sw = div().id(SharedString::from(format!("phd-c{k}"))).h(px(us * 20.0)).cursor_pointer()
                    .border_2().border_color(if on { ch.accent } else { ch.control_border }).rounded(px(2.0));
                let sw = match hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
                    Some(v) => sw.w(px(us * 20.0)).bg(gpui::rgb(v)),
                    None => sw.px(px(us * 6.0)).flex().items_center().text_size(px(us * 11.0)).text_color(ch.text).child(label),
                };
                swatches = swatches.child(sw.on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() {
                        d.color = pick.clone();
                        d.font_touched = true;
                    }
                    cx.notify();
                })));
            }
            div().flex().flex_col().gap(px(us * 10.0)).pt(px(us * 6.0))
                .child(div().flex().flex_row().gap(px(us * 10.0))
                    .child(col(170.0, ui::t!("phd_font_name"), name_list))
                    .child(col(100.0, ui::t!("phd_font_style"), style_list))
                    .child(col(70.0, ui::t!("phd_font_size"), size_list)))
                .child(div().flex().flex_col().gap(px(us * 4.0)).child(header(&ch, us, ui::t!("phd_font_color"))).child(swatches))
        };
        let body = div().p(px(us * 15.0)).flex().flex_col().gap(px(us * 8.0)).min_h(px(us * 275.0))
            .child(tabs)
            .child(page);
        crate::form::dialog(&ch, us, 400.0, ui::t!("phonetic_settings"), cx, body, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window starts from the settings of the active cell, OK puts the choice on every text
    /// cell of the selection in one step for Undo, and the guide is drawn in the chosen kind.
    #[gpui::test]
    fn the_settings_go_to_the_selected_cells_in_one_undo_step(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            let (a1, a2, a3) = (Pos::new(0, 0), Pos::new(1, 0), Pos::new(2, 0));
            for (p, t, r) in [(a1, "斎藤", "サイトウ"), (a2, "渡辺", "ワタナベ")] {
                this.book.sheets[0].set(p, book::Cell::input(t));
                this.book.sheets[0].phonetics.insert(p, r.into());
                this.book.sheets[0].phonetic_show.insert(p);
            }
            this.book.sheets[0].set(a3, book::Cell::input("12"));
            this.cursor = a1;
            this.anchor = Some(a3);
            this.sync_input();
            this.open_phonetic_dlg();
            let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.as_mut() else { panic!("no window") };
            // Excel's defaults: full-width katakana, left; only the text cells are the target
            assert_eq!((d.kind, d.align), (PhoneticType::FullKatakana, GuideAlign::Left));
            assert_eq!(d.cells, vec![a1, a2]);
            d.kind = PhoneticType::Hiragana;
            d.align = GuideAlign::Center;
            let Some(Form { data: FormData::Phonetic(d), .. }) = this.form.take() else { panic!() };
            this.phonetic_dlg_ok(d);
            for p in [a1, a2] {
                let l = this.sheet().phonetic_look.get(&p).expect("settings on a text cell");
                assert_eq!((l.kind, l.align), (PhoneticType::Hiragana, GuideAlign::Center));
                assert!(l.font.is_none(), "the font was not touched");
            }
            assert!(this.sheet().phonetic_look.get(&a3).is_none());
            let g = book::phonetic_guide(this.sheet(), a1).expect("the guide shows");
            assert_eq!((g.text.as_str(), g.align), ("さいとう", GuideAlign::Center));
            // One Undo takes both back
            this.undo_sheet();
            assert!(this.sheet().phonetic_look.is_empty());
            this.redo_sheet();
            assert_eq!(this.sheet().phonetic_look.len(), 2);
        });
    }

    /// A cell with no text has nothing to set: the window does not open
    #[gpui::test]
    fn the_window_does_not_open_without_a_text_cell(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _cx| {
            this.cursor = Pos::new(0, 0);
            this.open_phonetic_dlg();
            assert!(this.form.is_none());
            assert_eq!(this.status.to_string(), ui::t!("phonetic_no_text"));
        });
    }

    #[test]
    fn the_default_size_of_a_guide_is_six_tenths_of_the_text() {
        assert_eq!(default_size(10.0), 6.0);
        assert_eq!(default_size(11.0), 6.5);
        assert_eq!(default_size(12.0), 7.0);
    }
}

//! The phonetic guide (furigana) of a cell: showing it above the text, and editing the reading.
//! The reading is kept in `Sheet::phonetics` (xlsx `rPh`) in katakana, and the cells that show
//! it are in `Sheet::phonetic_show` (xlsx `c@ph`), as in Excel.

use crate::*;
use lang::ja::yomi;

/// The reading the dictionary gives for `text`, in katakana, and whether every kanji had one
/// (a kanji without a reading stays as it is). `None` when the dictionary is not installed.
pub(crate) fn suggest(text: &str) -> Option<(String, bool)> {
    yomi::katakana_reading(text)
}

impl Calc {
    /// The cells with text in the selection, in order
    pub(crate) fn text_cells_in_selection(&self) -> Vec<(Pos, String)> {
        let (a, b) = self.sel_rect();
        let mut v = Vec::new();
        for (p, c) in self.sheet().cells.range(a..=b) {
            if p.col < a.col || p.col > b.col {
                continue;
            }
            if let (Value::Text(t), None) = (&c.value, &c.formula) {
                if !t.is_empty() {
                    v.push((*p, t.clone()));
                }
            }
        }
        v
    }

    /// Show or hide the phonetic guide of the selected cells. The cells that show it are hidden
    /// when every one of them does; otherwise all are shown, and a cell with no reading gets the
    /// one from the dictionary. One step for Undo.
    pub(crate) fn phonetic_show_cmd(&mut self) {
        self.commit();
        if self.part_ro() || self.sel_locked() {
            self.refuse_locked();
            return;
        }
        if self.is_large() {
            self.status = ui::t!("not_available_large_table").into();
            return;
        }
        let cells = self.text_cells_in_selection();
        if cells.is_empty() {
            self.status = ui::t!("phonetic_no_text").into();
            return;
        }
        // The cells that have a reading decide (a cell with nothing to show is never on)
        let with_reading: Vec<&(Pos, String)> =
            cells.iter().filter(|(p, _)| self.sheet().phonetics.contains_key(p)).collect();
        let all_on = !with_reading.is_empty()
            && with_reading.iter().all(|(p, _)| self.sheet().phonetic_show.contains(p));
        self.checkpoint();
        if all_on {
            for (p, _) in &cells {
                self.sheet_mut().regrow_for_guide(*p, |sh| {
                    sh.phonetic_show.remove(p);
                });
            }
            self.status = ui::tf!("phonetic_hidden", cells.len()).into();
        } else {
            let mut shown = 0usize;
            let mut skipped = 0usize;
            let mut no_dict = false;
            for (p, t) in &cells {
                if !self.sheet().phonetics.contains_key(p) {
                    match suggest(t) {
                        Some((r, true)) => {
                            if kata_eq(&r, t) {
                                // Kana and ASCII only: the text is its own reading
                                skipped += 1;
                                continue;
                            }
                            let sh = self.sheet_mut();
                            sh.phonetics.insert(*p, r);
                            sh.phonetic_seg.remove(p);
                        }
                        Some((_, false)) => {
                            skipped += 1;
                            continue;
                        }
                        None => {
                            no_dict = true;
                            skipped += 1;
                            continue;
                        }
                    }
                }
                // The row grows to hold the guide above the text (Excel does so too), unless
                // the row has a height of its own
                self.sheet_mut().regrow_for_guide(*p, |sh| {
                    sh.phonetic_show.insert(*p);
                });
                shown += 1;
            }
            self.status = if no_dict && shown == 0 {
                ui::t!("furigana_needs_dictionary").into()
            } else if skipped > 0 {
                ui::tf!("phonetic_skipped", skipped).into()
            } else {
                ui::tf!("phonetic_shown", shown).into()
            };
        }
        self.dirty = true;
    }

    /// Opens the box that edits the reading of the active cell. A cell with no reading gets the
    /// dictionary's as the first guess (Excel asks the IME to convert the text back).
    pub(crate) fn phonetic_edit_cmd(&mut self) {
        self.commit();
        if self.part_ro() || self.cell_locked(self.cursor) {
            self.refuse_locked();
            return;
        }
        if self.is_large() {
            self.status = ui::t!("not_available_large_table").into();
            return;
        }
        let at = self.cursor;
        let text = match self.sheet().get(at) {
            Some(c) if c.formula.is_none() => match &c.value {
                Value::Text(t) if !t.is_empty() => t.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        if text.is_empty() {
            self.status = ui::t!("phonetic_no_text").into();
            return;
        }
        let init = match self.sheet().phonetics.get(&at) {
            Some(r) => r.clone(),
            None => suggest(&text).map(|(r, _)| r).unwrap_or_default(),
        };
        let mut ed = Editor::new(&init);
        ed.select_all();
        self.prompt = Some(("phonetic-edit", ed));
    }

    /// The OK of the box: the reading of the active cell becomes `text` (empty removes it).
    pub(crate) fn finish_phonetic_edit(&mut self, text: &str) {
        let at = self.cursor;
        let text = text.trim();
        let old = self.sheet().phonetics.get(&at).cloned();
        let new = (!text.is_empty()).then(|| text.to_string());
        if old == new {
            return;
        }
        self.checkpoint();
        self.sheet_mut().regrow_for_guide(at, |sh| {
            match &new {
                Some(r) => {
                    sh.phonetics.insert(at, r.clone());
                }
                None => {
                    sh.phonetics.remove(&at);
                }
            }
            sh.phonetic_seg.remove(&at);
        });
        self.dirty = true;
        self.status = match new {
            Some(r) => ui::tf!("phonetic_set", at.a1(), r).into(),
            None => ui::tf!("phonetic_cleared", at.a1()).into(),
        };
    }
}

/// Whether the reading is the text itself (compared as hiragana)
fn kata_eq(reading: &str, text: &str) -> bool {
    yomi::kata_to_hira(reading) == yomi::kata_to_hira(text)
}

impl Calc {
    /// The readings of the cells that show them, drawn small above the text of the cell
    /// (Excel's phonetic guide): at the top of the cell, over the text that stands in the lower
    /// part of the row. They are laid over the grid like the other overlays; a reading is cut at
    /// the cell's edge. The size and the place follow `book::phonetic_guide`, which the printer
    /// uses too.
    pub(crate) fn phonetic_overlays(&self) -> Vec<gpui::AnyElement> {
        use gpui::{div, prelude::*, px};
        let sh = self.sheet();
        let mut out = Vec::new();
        for p in &sh.phonetic_show {
            let Some(g) = book::phonetic_guide(sh, *p) else { continue };
            let Some(cell) = sh.get(*p) else { continue };
            if sh.covered_by_merge(*p) {
                continue;
            }
            let Some((x, y)) = self.cell_origin_px(*p) else { continue };
            let w = self.col_px(p.col);
            let text_pt = cell.fmt.size_c.map_or(11.0, |c| c as f32 / 100.0);
            let size = g.size_pt(text_pt) * 96.0 / 72.0 * self.zoom;
            let mut d = div().absolute().left(px(x)).top(px(y + self.zoom)).w(px(w)).h(px(size * 1.3))
                .overflow_hidden().flex().flex_row().text_size(px(size)).text_color(crate::view::AUTO_CELL_TEXT);
            if let Some(f) = g.font {
                if let Some(c) = f.color.as_deref().and_then(|h| u32::from_str_radix(h, 16).ok()) {
                    d = d.text_color(gpui::rgb(c));
                }
                if let Some(n) = &f.name {
                    d = d.font_family(gpui::SharedString::from(n.clone()));
                }
                if f.bold {
                    d = d.font_weight(gpui::FontWeight::BOLD);
                }
                if f.italic {
                    d = d.italic();
                }
            }
            d = match g.align {
                book::GuideAlign::Center => d.justify_center(),
                book::GuideAlign::Distributed => d.justify_between().px(px(2.0 * self.zoom)),
                _ => d.pl(px(2.0 * self.zoom)),
            };
            let (italic, font) = g.font.map_or((false, None), |f| (f.italic, f.name.as_deref()));
            if g.align == book::GuideAlign::Distributed {
                for ch in g.clusters() {
                    d = d.child(crate::slant::text(ch.to_string(), italic, font));
                }
            } else {
                d = d.child(crate::slant::text(g.text.clone(), italic, font));
            }
            out.push(d.into_any_element());
        }
        out
    }
}

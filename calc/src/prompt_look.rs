//! What the text of an input box does: the look of cells, shapes and the page
use crate::*;

impl Calc {
    /// `col-width` / `row-height`
    pub(crate) fn prompt_col_width(&mut self, kind: &'static str, text: String) {
        let is_col = kind == "col-width";
        let (a, b) = self.sel_rect();
        let t = text.trim();
        if t.is_empty() {
            self.checkpoint();
            if is_col {
                for c in a.col..=b.col {
                    self.sheet_mut().col_mm.remove(&c);
                    self.sheet_mut().col_xlsx.remove(&c);
                }
            } else {
                for r in a.row..=b.row {
                    self.sheet_mut().row_height.remove(&r);
                }
            }
            self.dirty = true;
            self.status = ui::t!("reset_default_size").into();
            return;
        }
        let Ok(v) = t.parse::<f32>() else {
            self.status = ui::t!("use_ascii_digits_e").into();
            self.prompt = Some((kind, Editor::new(t)));
            return;
        };
        let ok = if is_col { (0.0..=255.0).contains(&v) } else { (0.0..=409.0).contains(&v) };
        if !ok {
            self.status = if is_col {
                ui::t!("column_width_must_0").into()
            } else {
                ui::t!("row_height_must_0").into()
            };
            self.prompt = Some((kind, Editor::new(t)));
            return;
        }
        self.checkpoint();
        if is_col {
            let basis = self.book.col_basis;
            for c in a.col..=b.col {
                self.sheet_mut().set_col_xlsx(c, v, &basis);
            }
            self.status = ui::tf!("column_width_set_columns", v, b.col - a.col + 1).into();
        } else {
            for r in a.row..=b.row {
                self.sheet_mut().row_height.insert(r, v);
            }
            self.status = ui::tf!("row_height_set_pt", v, b.row - a.row + 1).into();
        }
        self.dirty = true;
    }

    /// `hf-edit`
    pub(crate) fn prompt_hf_edit(&mut self, text: String) {
        let Some((footer, slot)) = self.hf_pend.take() else { return };
        self.checkpoint();
        let raw = if footer {
            self.sheet().footer.clone()
        } else {
            self.sheet().header.clone()
        };
        let (mut l, mut c, mut r) =
            book::hf_split(raw.as_deref().unwrap_or(""));
        match slot { 0 => l = text.clone(), 1 => c = text.clone(), _ => r = text.clone() }
        let joined = book::hf_join(&l, &c, &r);
        let val = if joined.is_empty() { None } else { Some(joined) };
        if footer {
            self.sheet_mut().footer = val;
        } else {
            self.sheet_mut().header = val;
        }
        self.dirty = true;
        self.status = if text.is_empty() {
            ui::t!("section_removed").into()
        } else {
            ui::t!("added_header_footer_visible").into()
        };
    }

    /// `font-color-rgb` / `fill-color-rgb`
    pub(crate) fn prompt_font_color_rgb(&mut self, kind: &'static str, text: String) {
        let is_font = kind == "font-color-rgb";
        let t = text.trim().trim_start_matches('#').to_uppercase();
        if t.is_empty() {
            if is_font {
                self.fmt(|f| f.color = None);
                self.status = ui::t!("font_colour_reset_automatic").into();
            } else {
                self.fmt(|f| f.fill = None);
                self.status = ui::t!("fill_removed").into();
            }
        } else if t.len() == 6 && u32::from_str_radix(&t, 16).is_ok() {
            self.add_recent_color(&t);
            let c = Some(t.clone());
            if is_font {
                self.last_font_color = c.clone();
                self.fmt(move |f| f.color = c.clone());
                self.status = ui::tf!("font_colour_set", format!("#{t}")).into();
            } else {
                self.last_fill_color = c.clone();
                self.fmt(move |f| f.fill = c.clone());
                self.status = ui::tf!("fill_set", format!("#{t}")).into();
            }
        } else {
            self.status = ui::t!("cant_read_colour_6").into();
            self.prompt = Some((kind, Editor::new(&t)));
        }
    }

    /// `fill-bg-rgb`
    pub(crate) fn prompt_fill_bg_rgb(&mut self, kind: &'static str, text: String) {
        let t = text.trim().trim_start_matches('#').to_uppercase();
        if t.is_empty() {
            self.fmt(|f| f.fill_bg = Some("FFFFFF".into()));
            self.status = ui::t!("pattern_background_back_white").into();
        } else if t.len() == 6 && u32::from_str_radix(&t, 16).is_ok() {
            let c = Some(t.clone());
            self.fmt(move |f| f.fill_bg = c.clone());
            self.status = ui::tf!("pattern_background_set", format!("#{t}")).into();
        } else {
            self.status = ui::t!("cant_read_colour_6").into();
            self.prompt = Some((kind, Editor::new(&t)));
        }
    }

    /// `text-angle`
    pub(crate) fn prompt_text_angle(&mut self, text: String) {
        let t = text.trim().replace('°', "");
        match t.parse::<i32>() {
            Ok(d) if (-90..=90).contains(&d) => {
                let enc: Option<i32> = if d == 0 {
                    None
                } else if d > 0 {
                    Some(d)
                } else {
                    Some(90 - d) // -30 → 120(xlsx の encode)
                };
                self.fmt(move |f| f.rotation = enc);
                self.status = if d == 0 {
                    ui::t!("text_orientation_reset").into()
                } else {
                    ui::tf!("text_rotated_degrees_positive", d).into()
                };
            }
            _ => {
                self.status =
                    ui::t!("cant_read_angle_number").into();
                self.prompt = Some(("text-angle", Editor::new(&t)));
            }
        }
    }

    /// `tab-color-rgb`
    pub(crate) fn prompt_tab_color_rgb(&mut self, kind: &'static str, text: String) {
        let t = text.trim().trim_start_matches('#').to_uppercase();
        if t.is_empty() {
            self.set_tab_color("no_colour");
        } else if t.len() == 6 && u32::from_str_radix(&t, 16).is_ok() {
            self.add_recent_color(&t);
            self.set_tab_color(&format!("#{t}"));
        } else {
            self.status = ui::t!("cant_read_colour_6").into();
            self.prompt = Some((kind, Editor::new(&t)));
        }
    }

    /// `border-color-rgb`
    pub(crate) fn prompt_border_color_rgb(&mut self, text: String) {
        let t = text.trim().trim_start_matches('#').to_string();
        self.pen_theme = None;
        if t.is_empty() {
            self.pen_color = None;
            self.status = ui::t!("line_colour_automatic_black").into();
        } else if t.len() == 6 {
            if let Ok(v) = u32::from_str_radix(&t, 16) {
                self.add_recent_color(&t.to_uppercase());
                self.pen_color = Some(v);
                self.status = ui::tf!("line_colour_applies_when_draw", t.to_uppercase()).into();
            } else {
                self.status = ui::t!("cant_read_colour_6").into();
                self.prompt = Some(("border-color-rgb", Editor::new(&t)));
            }
        } else {
            self.status = ui::t!("cant_read_colour_6").into();
            self.prompt = Some(("border-color-rgb", Editor::new(&t)));
        }
    }

    /// `numfmt-custom`
    pub(crate) fn prompt_numfmt_custom(&mut self, text: String) {
        if text.is_empty() {
            self.fmt(|f| f.number_format = None);
            self.status = ui::t!("number_format_reset_general").into();
        } else {
            let code = text.clone();
            self.fmt(move |f| f.number_format = Some(code.clone()));
            self.status = ui::tf!(
                "number_format_code_set",
                text
            )
            .into();
        }
    }

    /// `shape-fill-rgb` / `shape-line-rgb`
    pub(crate) fn prompt_shape_fill_rgb(&mut self, kind: &'static str, text: String) {
        let is_fill = kind == "shape-fill-rgb";
        let t = text.trim().trim_start_matches('#').to_uppercase();
        if t.is_empty() {
            self.shape_edit(|sp| {
                if is_fill {
                    sp.fill = None;
                } else {
                    sp.line = None;
                }
            });
            self.status = if is_fill {
                ui::t!("fill_removed").into()
            } else {
                ui::t!("removed_line").into()
            };
        } else if t.len() == 6 && u32::from_str_radix(&t, 16).is_ok() {
            let c = t.clone();
            self.shape_edit(move |sp| {
                if is_fill {
                    sp.fill = Some(c);
                } else {
                    sp.line = Some(c);
                }
            });
            self.status = if is_fill {
                ui::tf!("fill_set", format!("#{t}")).into()
            } else {
                ui::tf!("made_line", format!("#{t}")).into()
            };
        } else {
            self.status = ui::t!("cant_read_colour_6").into();
            self.prompt = Some((kind, Editor::new(&t)));
        }
    }

    /// `shape-rot`
    pub(crate) fn prompt_shape_rot(&mut self, text: String) {
        let t = text.trim().replace('°', "");
        if t.is_empty() {
            self.shape_edit(|sp| sp.rot = 0.0);
            self.status = ui::t!("rotation_reset").into();
        } else {
            match t.parse::<f32>() {
                Ok(d) if d.is_finite() => {
                    let d = d.rem_euclid(360.0);
                    self.shape_edit(move |sp| sp.rot = d);
                    self.status =
                        ui::tf!("rotated_clockwise", format!("{d:.0}")).into();
                }
                _ => {
                    self.status =
                        ui::t!("cant_read_angle_one").into();
                    self.prompt = Some(("shape-rot", Editor::new(&t)));
                }
            }
        }
    }
}

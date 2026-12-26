//! Commands of form fields
use crate::*;

impl Writer {
    /// `controls` / `form-text` / `form-image` / `form-email` and others
    pub(crate) fn cmd_controls(&mut self, id: &str) {
        self.checkpoint(false); // 記入欄
        use typeset::SdtKind as K;
        let kind = match id {
            "form-image" => K::Picture,
            "form-email" => K::Email,
            "form-phone" => K::Phone,
            "form-complex" => K::Complex,
            "form-signature" => K::Signature,
            "form-date" => K::Date,
            _ => K::Text,
        };
        self.insert_sdt(kind, Vec::new());
    }

    /// `form-checkbox` / `form-radio`
    pub(crate) fn cmd_form_checkbox(&mut self, id: &str) {
        self.checkpoint(false); // 記入欄(チェック・ラジオ)
        self.switch_target(Target::Body);
        if self.toggle_check() {
            return;
        }
        // 記入だけの保護では、新しい欄は置けない
        if self.prot_mode() == Some("forms") {
            self.status = ui::t!("put_cursor_inside_field").into();
            return;
        }
        let kind = if id == "form-radio" {
            typeset::SdtKind::Radio
        } else {
            typeset::SdtKind::Checkbox
        };
        // 選んでいなければ ☐ を置いて、それを欄にする
        if self.ed.selection().is_empty() {
            let at = self.ed.cursor();
            self.ed.insert("☐");
            self.on_edited();
            self.ed.move_to(at, false);
            self.ed.move_to(at + "☐".len(), true);
        }
        self.insert_sdt(kind, Vec::new());
        // The caret stands after the control, so typing goes behind it and does not
        // replace the box that is still selected
        let end = self.ed.selection().end;
        self.ed.move_to(end, false);
    }

    /// `form-combo` / `form-dropdown`
    pub(crate) fn cmd_form_combo(&mut self, id: &str) {
        // Already in the field: the choice goes round. The field's own text is replaced
        // (not the first place in the document that holds the same word), also after
        // free typing, in one step of undo
        if let Some(sd) = self.sdt_at() {
            let range = self.doc.sdt_range_at(self.ed.cursor());
            if let (false, Some(range)) = (sd.items.is_empty(), range) {
                let text = self.ed.text().to_string();
                let now = text.get(range.clone()).unwrap_or("").to_string();
                let next = match sd.items.iter().position(|it| *it == now) {
                    Some(cur) => sd.items[(cur + 1) % sd.items.len()].clone(),
                    None => sd.items[0].clone(),
                };
                self.checkpoint(false);
                self.ed.move_to(range.start, false);
                self.ed.move_to(range.end, true);
                self.ed.insert(&next);
                // A button is not typing (a drop-down is a field that cannot be typed in)
                self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
                // Replacing the text drops the mark of the field: put it back
                let sd2 = sd.clone();
                self.doc.apply_char_format(range.start..range.start + next.len(), move |f| {
                    f.sdt = Some(Box::new(sd2.clone()))
                });
                self.edited_by_button();
                self.status = ui::tf!("selected", next).into();
                return;
            }
        }
        // 記入だけの保護では、新しい欄は置けない
        if self.prot_mode() == Some("forms") {
            self.status = ui::t!("put_cursor_inside_field").into();
            return;
        }
        self.sd_kind = if id == "form-combo" {
            typeset::SdtKind::Combo
        } else {
            typeset::SdtKind::Dropdown
        };
        self.sd_ed = Editor::new("");
        self.sd_open = true;
        self.status =
            ui::t!("type_choices_comma_separated").into();
    }

    /// `form-name`
    pub(crate) fn cmd_form_name(&mut self) {
        self.switch_target(Target::Body);
        let Some(sd) = self.sdt_at() else {
            self.status =
                ui::t!("put_cursor_inside_field").into();
            return;
        };
        // いまの名前をパネルに前置き(種類の既定名のままなら空)
        let now = if sd.tag == sd.kind.as_tag() {
            String::new()
        } else {
            sd.tag.clone()
        };
        let mut ed = Editor::new(&now);
        ed.move_to(now.len(), false);
        self.sd_ed = ed;
        self.sd_naming = true;
        self.sd_open = true;
        self.status =
            ui::t!("type_field_name_press").into();
    }
}

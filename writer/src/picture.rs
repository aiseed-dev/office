//! The picked picture: reset to the actual size and replace by a picture from a file (the
//! buttons of Euro-Office's image settings), each one step of Undo

use crate::*;

impl Writer {
    /// The size (mm) the picked picture has when it is shown at 96 dpi: Euro-Office's "Actual
    /// Size". `None` when no picture is picked
    pub(crate) fn picture_natural_mm(&self) -> Option<(f32, f32)> {
        let (bytes, _, _, _) = self.picked_picture()?;
        let (pw, ph) = image_px(&bytes)?;
        Some((pw as f32 * 25.4 / 96.0, ph as f32 * 25.4 / 96.0))
    }

    /// "Actual size": the picked picture gets the size of its pixels at 96 dpi
    pub(crate) fn picture_actual_size(&mut self) {
        let Some((w, h)) = self.picture_natural_mm() else { return };
        let Some(b) = self.selection_box() else { return };
        if (b.w_mm - w).abs() < 0.01 && (b.h_mm - h).abs() < 0.01 {
            return;
        }
        self.drawing_checkpoint();
        self.rp_resize(Some(w), Some(h));
        self.status = ui::t!("rp_image_settings_set").into();
    }

    /// "Replace Image" from a file: asks for the file and replaces the picked picture
    pub(crate) fn picture_replace_from_file(&mut self) {
        if self.picked_picture().is_none() {
            return;
        }
        let Some(path) = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "gif", "bmp"]).pick_file() else { return };
        self.picture_replace(&path);
    }

    /// The picked picture shows the picture of `path`; its size and its place stay, as in
    /// Euro-Office. Only a picture in the line is replaced
    pub(crate) fn picture_replace(&mut self, path: &std::path::Path) -> bool {
        let Some((kind, index)) = self.draw_sel else { return false };
        if kind != paper::BoxKind::Inline || self.view_only {
            self.status = ui::t!("only_png_jpeg_svg").into();
            return false;
        }
        let Ok(bytes) = std::fs::read(path) else { return false };
        if image_px(&bytes).is_none() {
            self.status = ui::t!("only_png_jpeg_svg").into();
            return false;
        }
        self.drawing_checkpoint();
        if self.doc.replace_inline_picture(index, std::sync::Arc::new(bytes)) {
            self.dirty = true;
            self.lay();
            self.status = ui::t!("rp_image_settings_set").into();
            true
        } else {
            self.undo_stack.pop();
            false
        }
    }
}

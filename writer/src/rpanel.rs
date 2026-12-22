//! The right panel of the document: a strip of icons at the right edge (paragraph, table,
//! image, shape, chart, text art) and the panel of the selected kind, as Euro-Office's
//! RightMenu, ParagraphSettings, TableSettings, ImageSettings and ShapeSettings arrange them
//! (vendor/web-apps/apps/documenteditor/main/app). The panel follows the selection: the cursor in
//! a table shows the table panel, a picked picture the image panel, a picked shape the shape
//! panel, otherwise the paragraph panel. The icon of a kind that does not apply is drawn faint and
//! does nothing. The panels of the styles and of the folder's files are ours only (Euro-Office
//! has none) and sit under the icons of Euro-Office.
//!
//! The controls are wired by id: `rp_value_text` / `rp_apply` for a number field,
//! `rp_checked` / `rp_toggle` for a check box, `rp_press` for a button, `rp_pick` for the item of
//! a drop-down. A number field takes the typing of the keys while it is open (`rp_field`).

use crate::*;
use crate::drawing_pick::{DrawDrag, DrawGrab};
use ui::theme::Chrome;

/// pt in one cm
const CM_PT: f32 = 72.0 / 2.54;
/// twips in one cm
const CM_TW: f32 = 1440.0 / 2.54;

/// The kinds of panel of Euro-Office's right strip
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RpKind {
    Paragraph,
    Table,
    Image,
    Shape,
    Chart,
}

impl RpKind {
    const ALL: [RpKind; 5] = [RpKind::Paragraph, RpKind::Table, RpKind::Image, RpKind::Shape, RpKind::Chart];

    fn icon(self) -> &'static str {
        match self {
            RpKind::Paragraph => "rp-paragraph",
            RpKind::Table => "rp-table",
            RpKind::Image => "rp-image",
            RpKind::Shape => "rp-shape",
            RpKind::Chart => "rp-chart",
        }
    }

    fn id(self) -> &'static str {
        match self {
            RpKind::Paragraph => "rf-here",
            RpKind::Table => "rf-table",
            RpKind::Image => "rf-image",
            RpKind::Shape => "rf-shape",
            RpKind::Chart => "rf-chart",
        }
    }
}

/// Colours and the screen scale of one drawing of the panel
#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub(crate) c: Chrome,
    pub(crate) us: f32,
}

/// The colours of the palette: the first rows are Word's theme colours with their shades, the
/// last row the standard colours
const PALETTE: [[u32; 10]; 6] = [
    [0xFFFFFF, 0x000000, 0xEEECE1, 0x1F497D, 0x4F81BD, 0xC0504D, 0x9BBB59, 0x8064A2, 0x4BACC6, 0xF79646],
    [0xF2F2F2, 0x7F7F7F, 0xDDD9C3, 0xC6D9F0, 0xDBE5F1, 0xF2DCDB, 0xEBF1DD, 0xE5E0EC, 0xDBEEF3, 0xFDEADA],
    [0xD8D8D8, 0x595959, 0xC4BD97, 0x8DB3E2, 0xB8CCE4, 0xE5B9B7, 0xD7E3BC, 0xCCC1D9, 0xB7DDE8, 0xFBD5B5],
    [0xBFBFBF, 0x3F3F3F, 0x938953, 0x548DD4, 0x95B3D7, 0xD99694, 0xC3D69B, 0xB2A2C7, 0x92CDDC, 0xFAC08F],
    [0xA5A5A5, 0x262626, 0x494429, 0x17365D, 0x366092, 0x953734, 0x76923C, 0x5F497A, 0x31859B, 0xE36C09],
    [0xC00000, 0xFF0000, 0xFFC000, 0xFFFF00, 0x92D050, 0x00B050, 0x00B0F0, 0x0070C0, 0x002060, 0x7030A0],
];

fn hex(rgb: u32) -> String {
    format!("{rgb:06X}")
}

/// "0.35" for 0.35 and "1" for 1.0: the shortest text that shows the number to two places
pub(crate) fn num_text(v: f32) -> String {
    num(v)
}

fn num(v: f32) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() { "0".into() } else { s.into() }
}

impl Look {
    /// A section heading of the panel. The panel's own face has no bold for Chinese, Japanese
    /// and Korean letters, so `ui::uifont` names a family that has one; with none installed the
    /// default family stays.
    pub(crate) fn header(&self, t: &str) -> gpui::Div {
        let family = ui::uifont::ui_family();
        div().text_size(px(self.us * 11.0)).font_weight(gpui::FontWeight::BOLD).text_color(self.c.text)
            .when_some(family, |d, f| d.font_family(f))
            .child(SharedString::from(t.to_string()))
    }

    pub(crate) fn label(&self, t: &str) -> gpui::Div {
        div().text_size(px(self.us * 11.0)).text_color(self.c.text).child(SharedString::from(t.to_string()))
    }

    /// The label and the heading of a dialog: Euro-Office sets them 12 px (the panel's are 11 px)
    pub(crate) fn dlabel(&self, t: &str) -> gpui::Div {
        self.label(t).text_size(px(self.us * 12.0))
    }

    pub(crate) fn dheader(&self, t: &str) -> gpui::Div {
        self.header(t).text_size(px(self.us * 12.0))
    }

    pub(crate) fn sep(&self) -> gpui::Div {
        div().w_full().h(px(1.0)).bg(self.c.divider).my(px(self.us * 6.0))
    }

    /// The frame of an input: 22 px high with a 1 px edge (`--form-control-size`)
    pub(crate) fn frame(&self, w: Option<f32>, focus: bool) -> gpui::Div {
        let d = div().h(px(self.us * ui::theme::size::CONTROL_H)).flex().flex_row().items_center()
            .border_1().rounded(px(4.0)).bg(self.c.toolbar)
            .border_color(if focus { self.c.input_focus } else { self.c.control_border })
            .when(focus, |d| d.shadow(vec![ui::controls::focus_ring(self.c.input_focus)]));
        match w {
            Some(w) => d.w(px(self.us * w)),
            None => d.flex_1().min_w(px(0.0)),
        }
    }
}

/// A border button's glyph: a faint 14 px square with its cross, and the edges the button sets
/// drawn in the accent colour (`top`, `left`, `bottom`, `right`, inner horizontal, inner vertical)
pub(crate) fn border_glyph_pub(look: &Look, edges: [bool; 6]) -> gpui::Div {
    border_glyph(look, edges)
}

pub(crate) fn border_glyph(look: &Look, edges: [bool; 6]) -> gpui::Div {
    let s = look.us * 14.0;
    let faint = look.c.text3;
    let on = look.c.icon;
    let line = |x: f32, y: f32, w: f32, h: f32, lit: bool| {
        div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).bg(if lit { on } else { faint })
    };
    let t = if look.us >= 1.5 { 2.0 } else { 1.0 };
    div().relative().w(px(s)).h(px(s))
        .child(line(0.0, 0.0, s, t, edges[0]))
        .child(line(0.0, 0.0, t, s, edges[1]))
        .child(line(0.0, s - t, s, t, edges[2]))
        .child(line(s - t, 0.0, t, s, edges[3]))
        .child(line(0.0, s / 2.0 - t / 2.0, s, t, edges[4]))
        .child(line(s / 2.0 - t / 2.0, 0.0, t, s, edges[5]))
}

impl Writer {
    /// The paragraph the panel shows: the one at the cursor in the body, or the first of the cell
    pub(crate) fn rp_para(&self) -> Option<typeset::Paragraph> {
        // Typing in a text box of the file: the paragraph of the box at the caret
        if let Some(p) = self.box_para_at_caret() {
            return Some(p);
        }
        match self.target {
            Target::Body => {
                let (pi, _) = self.cursor_para();
                self.doc.paragraphs().nth(pi).cloned()
            }
            Target::Cell { table, row, col } => self
                .doc
                .tables()
                .nth(table)
                .and_then(|t| t.rows.get(row))
                .and_then(|r| r.get(col))
                .and_then(|c| c.paragraphs.first().cloned()),
        }
    }

    /// The table of the cursor's cell
    pub(crate) fn rp_table_pub(&self) -> Option<(&typeset::Table, usize, usize)> {
        self.rp_table()
    }

    pub(crate) fn table_edit_pub(&mut self, f: impl Fn(&mut typeset::Table)) {
        self.table_edit(f);
    }

    pub(crate) fn rp_table(&self) -> Option<(&typeset::Table, usize, usize)> {
        let (ti, row, col, _, _) = self.cursor_table()?;
        self.doc.tables().nth(ti).map(|t| (t, row, col))
    }

    /// A press on the strip icon of `k`: the icon of the panel that is shown collapses it, any
    /// other icon opens its panel. Returns whether the panel is collapsed afterwards
    pub(crate) fn rp_press_icon(&mut self, k: RpKind) -> bool {
        self.rp_commit();
        let same = !self.rp_folded && self.rp_tab == 0 && self.rp_kind_shown() == k;
        self.rp_folded = same;
        self.rp_tab = 0;
        self.rp_user_kind = Some(k);
        same
    }

    /// The width the right panel takes (px): none when hidden, the strip alone when collapsed
    pub(crate) fn rp_width(&self) -> f32 {
        if !self.rp_open {
            0.0
        } else if self.rp_folded {
            crate::panels::RP_FOLDED_W
        } else {
            crate::panels::RP_PANEL_W
        }
    }

    /// The kind of panel the selection asks for
    pub(crate) fn rp_kind_auto(&self) -> RpKind {
        if let Some((kind, index)) = self.draw_sel {
            return if self.drawing_is_picture(kind, index) { RpKind::Image } else { RpKind::Shape };
        }
        if self.shape_sel.is_some_and(|i| i < self.doc.shapes.len()) {
            return RpKind::Shape;
        }
        if self.cursor_table().is_some() {
            return RpKind::Table;
        }
        RpKind::Paragraph
    }

    /// Whether the panel of `k` has something to show now
    pub(crate) fn rp_available(&self, k: RpKind) -> bool {
        match k {
            RpKind::Paragraph => true,
            RpKind::Table => self.cursor_table().is_some(),
            RpKind::Image => self.draw_sel.is_some_and(|(kind, i)| self.drawing_is_picture(kind, i)),
            RpKind::Shape => {
                self.draw_sel.is_some_and(|(kind, i)| !self.drawing_is_picture(kind, i))
                    || self.shape_sel.is_some_and(|i| i < self.doc.shapes.len())
            }
            RpKind::Chart => false,
        }
    }

    /// The panel that is drawn: the icon the person pressed while it still applies, else the one
    /// the selection asks for. A change of the selection's kind takes the choice back
    pub(crate) fn rp_kind_shown(&mut self) -> RpKind {
        let auto = self.rp_kind_auto();
        if auto != self.rp_auto_last {
            // Euro-Office keeps the paragraph panel when the caret enters a table: the table panel
            // opens only when a table is inserted or its icon is pressed
            let stay = auto == RpKind::Table && self.rp_auto_last == RpKind::Paragraph && self.rp_user_kind.is_none();
            self.rp_auto_last = auto;
            self.rp_user_kind = stay.then_some(RpKind::Paragraph);
            self.rp_field = None;
            self.rp_combo = None;
        }
        match self.rp_user_kind {
            Some(k) if self.rp_available(k) => k,
            _ => auto,
        }
    }

    // ---- number fields -------------------------------------------------------------------

    /// (step, least, greatest) of a number field, in the unit it is shown in
    pub(crate) fn rp_range(id: &str) -> (f32, f32, f32) {
        if id.starts_with("d-") {
            return Self::dlg_range(id);
        }
        match id {
            "p-ls" => (0.01, 0.0, 9.0),
            "p-sb" | "p-sa" => (0.1, 0.0, 55.87),
            "p-il" | "p-ir" => (0.1, -55.87, 55.87),
            "p-isp" => (0.1, 0.0, 55.87),
            "t-h" | "t-w" => (0.1, 0.1, 55.87),
            "t-bw" => (0.25, 0.25, 6.0),
            "sh-lw" => (0.25, 0.0, 100.0),
            "i-w" | "i-h" => (0.1, 0.1, 55.87),
            _ => (0.1, 0.0, 100.0),
        }
    }

    /// The line spacing rule of the paragraph: 0 multiple, 1 at least, 2 exactly
    /// **The line spacing that is in effect for the paragraph**: its own, else its style's
    /// (with the styles it is based on), else the document's default. Returns the exact or
    /// at-least height when there is one, and the multiple otherwise.
    pub(crate) fn rp_line_eff(&self, p: &typeset::Paragraph) -> (Option<(f32, bool)>, f32) {
        if p.line_pt.is_some() || p.line_itta {
            return (p.line_pt, p.spacing());
        }
        if let Some((_, pl)) = p.style_id.as_deref().and_then(|id| self.doc.style_chain(id)) {
            if pl.line_pt.is_some() || pl.line_spacing.is_some() {
                return (pl.line_pt, pl.line_spacing.unwrap_or(1.0));
            }
        }
        (None, self.doc.line_spacing.unwrap_or_else(|| p.spacing()))
    }

    /// **The spacing before and after that is in effect for the paragraph** (pt): its own, else
    /// its style's (with the styles it is based on), else the document's default after-spacing.
    pub(crate) fn rp_space_eff(&self, p: &typeset::Paragraph) -> (f32, f32) {
        let chain = p.style_id.as_deref().and_then(|id| self.doc.style_chain(id)).map(|(_, pl)| pl);
        let before = if p.space_before_pt > 0.0 || p.before_itta {
            p.space_before_pt
        } else {
            chain.as_ref().and_then(|c| c.space_before_pt).unwrap_or(0.0)
        };
        let after = if p.space_after_pt > 0.0 || p.after_itta {
            p.space_after_pt
        } else {
            chain.as_ref().and_then(|c| c.space_after_pt).or(self.doc.space_after_pt).unwrap_or(0.0)
        };
        (before, after)
    }

    /// **The indents in effect** in twips: left, right and the first line (negative: hanging).
    /// What the paragraph does not state comes from its style.
    pub(crate) fn rp_indent_eff(&self, p: &typeset::Paragraph) -> (f32, f32, f32) {
        let chain = p.style_id.as_deref().and_then(|id| self.doc.style_chain(id)).map(|(_, pl)| pl);
        let mut left = left_tw(p);
        let mut right = p.right_twips as f32;
        let mut first = first_line_tw(p);
        if let Some(c) = &chain {
            if p.left_twips == 0 && p.indent == 0 {
                left = c.left_twips.unwrap_or(0) as f32;
            }
            if p.right_twips == 0 {
                right = c.right_twips.unwrap_or(0) as f32;
            }
            if p.first_line_twips == 0 && p.first_line_chars.is_none() {
                first = c.first_line_twips.unwrap_or(0) as f32;
            }
        }
        (left, right, first)
    }

    pub(crate) fn rp_line_rule(p: &typeset::Paragraph) -> u8 {
        match p.line_pt {
            Some((_, true)) => 2,
            Some((_, false)) => 1,
            None => 0,
        }
    }

    /// The first line rule of the paragraph: 0 none, 1 first line, 2 hanging
    pub(crate) fn rp_special_rule(p: &typeset::Paragraph) -> u8 {
        let tw = first_line_tw(p);
        if tw > 0.5 {
            1
        } else if tw < -0.5 {
            2
        } else {
            0
        }
    }

    /// The number a field shows (cm, or a multiple for the line spacing)
    pub(crate) fn rp_value_num(&self, id: &str) -> f32 {
        if id.starts_with("d-") {
            return self.dlg_num(id);
        }
        if let Some((t, row, col)) = self.rp_table().filter(|_| id.starts_with("t-")) {
            let n = t.rows.len().max(1);
            return match id {
                "t-h" => t.row_mm.get(row).copied().filter(|v| *v > 0.0).unwrap_or(0.0) / 10.0,
                // The width of the table's borders in pt (0 in the file is the ordinary 0.5 pt)
                "t-bw" => Some(t.borders.pt[0]).filter(|v| *v > 0.0).unwrap_or(0.5),
                _ => {
                    let _ = n;
                    t.col_mm.get(col).copied().unwrap_or(0.0) / 10.0
                }
            };
        }
        if id == "sh-lw" {
            return self.shape_sel.and_then(|i| self.doc.shapes.get(i)).map(|sp| sp.look.line_w).unwrap_or(0.0);
        }
        if id == "i-w" || id == "i-h" {
            if let Some(sp) = self.shape_sel.and_then(|i| self.doc.shapes.get(i)) {
                return if id == "i-w" { sp.w_mm } else { sp.h_mm } / 10.0;
            }
            return self.selection_box().map(|b| if id == "i-w" { b.w_mm } else { b.h_mm } / 10.0).unwrap_or(0.0);
        }
        let Some(p) = self.rp_para() else { return 0.0 };
        match id {
            "p-ls" => match self.rp_line_eff(&p) {
                (Some((pt, _)), _) => pt / CM_PT,
                (None, mult) => mult,
            },
            "p-sb" => self.rp_space_eff(&p).0 / CM_PT,
            "p-sa" => self.rp_space_eff(&p).1 / CM_PT,
            "p-il" => self.rp_indent_eff(&p).0 / CM_TW,
            "p-ir" => self.rp_indent_eff(&p).1 / CM_TW,
            "p-isp" => self.rp_indent_eff(&p).2.abs() / CM_TW,
            _ => 0.0,
        }
    }

    /// The text of a number field: the number and its unit ("0.35 センチ")
    pub(crate) fn rp_value_text(&self, id: &str) -> String {
        if id.starts_with("d-") {
            return self.dlg_text(id);
        }
        let v = self.rp_value_num(id);
        if id == "t-bw" || id == "sh-lw" {
            return format!("{} pt", num(v));
        }
        let multiple = id == "p-ls" && self.rp_para().is_some_and(|p| self.rp_line_eff(&p).0.is_none());
        if multiple {
            num(v)
        } else {
            format!("{} {}", num(v), ui::t!("rp_cm"))
        }
    }

    /// Puts a number into its field's property
    pub(crate) fn rp_apply(&mut self, id: &'static str, v: f32) {
        if self.is_marked_doc() && self.md_off_id(id) {
            return;
        }
        if id.starts_with("d-") {
            self.dlg_set(id, v);
            // A picture keeps its proportions in the dialog while the box is on
            if (id == "d-w" || id == "d-h") && self.dn("d-keep") > 0.5 && self.dn("d-ratio") > 0.0 {
                let r = self.dn("d-ratio");
                if id == "d-w" {
                    self.dlg_set("d-h", v / r);
                } else {
                    self.dlg_set("d-w", v * r);
                }
            }
            return;
        }
        let (_, lo, hi) = Self::rp_range(id);
        let v = v.clamp(lo, hi);
        match id {
            "p-ls" => {
                let rule = self.rp_para().map(|p| Self::rp_line_rule(&p)).unwrap_or(0);
                match rule {
                    0 => self.para(move |p| {
                        p.line_spacing = v.max(0.1);
                        p.line_itta = true;
                        p.line_pt = None;
                    }),
                    r => self.para(move |p| p.line_pt = Some(((v * CM_PT).max(1.0), r == 2))),
                }
            }
            "p-sb" => self.para(move |p| {
                p.space_before_pt = v * CM_PT;
                p.before_itta = true;
                p.auto_before = Some(false);
            }),
            "p-sa" => self.para(move |p| {
                p.space_after_pt = v * CM_PT;
                p.after_itta = true;
                p.auto_after = Some(false);
            }),
            "p-il" => self.para(move |p| {
                p.left_twips = (v * CM_TW).round() as i32;
                p.ind_itta = true;
                if p.list == ListKind::None {
                    p.indent = 0;
                }
            }),
            "p-ir" => self.para(move |p| {
                p.right_twips = (v * CM_TW).round() as i32;
                p.ind_itta = true;
            }),
            "p-isp" => {
                let rule = self.rp_para().map(|p| Self::rp_special_rule(&p)).unwrap_or(0);
                if rule != 0 {
                    let tw = (v * CM_TW).round() as i32;
                    self.para(move |p| {
                        p.first_line_twips = if rule == 2 { -tw } else { tw };
                        p.first_line_chars = None;
                        p.ind_itta = true;
                    });
                }
            }
            "t-bw" => self.table_edit(move |t| t.borders.pt = [v; 6]),
            "sh-lw" => {
                if let Some(i) = self.shape_sel.filter(|&i| i < self.doc.shapes.len()) {
                    self.checkpoint(false);
                    self.doc.shapes[i].look.line_w = v;
                    self.dirty = true;
                }
            }
            // A picture keeps its proportions, as Euro-Office's "Keep proportions" does
            "i-w" | "i-h" if self.shape_sel.is_some_and(|i| i < self.doc.shapes.len()) => {
                // A page-anchored shape: set its size directly
                let i = self.shape_sel.unwrap_or(0);
                self.checkpoint(false);
                let sp = &mut self.doc.shapes[i];
                if id == "i-w" {
                    sp.w_mm = (v * 10.0).max(1.0);
                } else {
                    sp.h_mm = (v * 10.0).max(1.0);
                }
            }
            "i-w" | "i-h" => {
                let Some(b) = self.selection_box() else { return };
                let keep = self.draw_sel.is_some_and(|(k, i)| self.drawing_is_picture(k, i)) && b.w_mm > 0.0 && b.h_mm > 0.0;
                self.drawing_checkpoint();
                if id == "i-w" {
                    self.rp_resize(Some(v * 10.0), keep.then(|| v * 10.0 * b.h_mm / b.w_mm));
                } else {
                    self.rp_resize(keep.then(|| v * 10.0 * b.w_mm / b.h_mm), Some(v * 10.0));
                }
            }
            "t-h" => {
                let Some((_, row, _)) = self.rp_table().map(|(t, r, c)| (t.rows.len(), r, c)) else { return };
                self.table_edit(move |t| {
                    if t.row_mm.len() < t.rows.len() {
                        t.row_mm.resize(t.rows.len(), 0.0);
                    }
                    t.row_mm[row] = v * 10.0;
                });
            }
            "t-w" => {
                let Some((_, _, col)) = self.rp_table().map(|(t, r, c)| (t.rows.len(), r, c)) else { return };
                self.table_edit(move |t| {
                    let n = t.rows.iter().map(|r| r.len()).max().unwrap_or(0);
                    if t.col_mm.len() < n {
                        // Columns of equal width take the text width between them
                        let total = 150.0f32;
                        let each = if t.col_mm.is_empty() { total / n.max(1) as f32 } else { *t.col_mm.last().unwrap_or(&20.0) };
                        t.col_mm.resize(n, each);
                    }
                    if col < t.col_mm.len() {
                        t.col_mm[col] = v * 10.0;
                    }
                });
            }
            _ => {}
        }
    }

    /// Opens a number field for typing
    pub(crate) fn rp_begin(&mut self, id: &'static str) {
        if self.is_marked_doc() && self.md_off_id(id) {
            return;
        }
        self.rp_commit();
        let first = if id.starts_with("s-") { self.dlg_text_value(id) } else { num(self.rp_value_num(id)) };
        self.rp_ed = Editor::new(&first);
        self.rp_ed.select_all();
        self.rp_field = Some(id);
        self.rp_combo = None;
    }

    /// Takes what is typed in the open field. A text that is not a number is dropped
    pub(crate) fn rp_commit(&mut self) {
        let Some(id) = self.rp_field.take() else { return };
        let text = self.rp_ed.text().to_string();
        if id.starts_with("s-") {
            if !self.colour_channel_commit(id, &text) {
                self.dlg_set_text(id, text);
            }
            return;
        }
        let digits: String = text.trim().chars().take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | ',')).collect();
        if let Ok(v) = digits.replace(',', ".").parse::<f32>() {
            self.rp_apply(id, v);
        }
    }

    /// One step of the arrows of a field
    pub(crate) fn rp_step(&mut self, id: &'static str, dir: f32) {
        if self.is_marked_doc() && self.md_off_id(id) {
            return;
        }
        self.rp_commit();
        let (step, _, _) = Self::rp_range(id);
        let v = (self.rp_value_num(id) / step).round() * step + dir * step;
        self.rp_apply(id, (v * 100.0).round() / 100.0);
    }

    /// A change of a table property, with a step of undo
    pub(crate) fn table_edit(&mut self, f: impl Fn(&mut typeset::Table)) {
        let Some((ti, _, _, _, _)) = self.cursor_table() else { return };
        self.checkpoint(false);
        self.flush_target();
        if let Some(t) = self.table_mut(ti) {
            f(t);
        }
        self.dirty = true;
        self.relayout_keep();
    }

    /// Takes the whole table the cursor is in out of the document
    pub(crate) fn table_delete(&mut self) {
        let Some((ti, _, _, _, _)) = self.cursor_table() else { return };
        self.checkpoint(false);
        self.flush_target();
        let mut n = 0;
        let mut at = None;
        for (i, b) in self.doc.blocks.iter().enumerate() {
            if matches!(b, typeset::Block::Table(_)) {
                if n == ti {
                    at = Some(i);
                    break;
                }
                n += 1;
            }
        }
        if let Some(i) = at {
            self.doc.blocks.remove(i);
        }
        self.retarget_fresh(Target::Body);
        self.dirty = true;
        self.relayout_keep();
    }

    // ---- check boxes ---------------------------------------------------------------------

    pub(crate) fn rp_checked(&self, id: &str) -> bool {
        if id.starts_with("d-") {
            return self.dlg_checked(id);
        }
        if id == "p-same" {
            return self.rp_para().is_some_and(|p| p.contextual_spacing == Some(true));
        }
        let Some((t, _, _)) = self.rp_table() else { return false };
        match id {
            "t-header" => t.look.first_row,
            "t-total" => t.look.last_row,
            "t-banded" => !t.look.no_h_band,
            "t-first" => t.look.first_col,
            "t-last" => t.look.last_col,
            "t-colband" => !t.look.no_v_band,
            "t-autofit" => !t.fixed_layout,
            "t-repeat" => t.header_row,
            _ => false,
        }
    }

    /// An event of the user: one step of undo of its own (the flag that says "this step took its
    /// checkpoint" is down before and after it, as `run_cmd` does)
    pub(crate) fn rp_toggle(&mut self, id: &'static str) {
        self.acted = false;
        self.rp_toggle_inner(id);
        self.acted = false;
    }

    fn rp_toggle_inner(&mut self, id: &'static str) {
        if self.is_marked_doc() && self.md_off_id(id) {
            return;
        }
        self.rp_commit();
        if id.starts_with("d-") {
            self.dlg_toggle(id);
            return;
        }
        if id == "p-same" {
            self.para(|p| p.contextual_spacing = Some(p.contextual_spacing != Some(true)));
            return;
        }
        let on = !self.rp_checked(id);
        self.table_edit(move |t| match id {
            "t-header" => t.look.first_row = on,
            "t-total" => t.look.last_row = on,
            "t-banded" => t.look.no_h_band = !on,
            "t-first" => t.look.first_col = on,
            "t-last" => t.look.last_col = on,
            "t-colband" => t.look.no_v_band = !on,
            "t-autofit" => t.fixed_layout = !on,
            "t-repeat" => t.header_row = on,
            _ => {}
        });
    }

    // ---- drop-downs ----------------------------------------------------------------------

    /// The items of a drop-down: (the number the pick gives back, the label)
    pub(crate) fn rp_items(id: &str) -> Vec<(u8, &'static str)> {
        if id.starts_with("d-") {
            return Self::dlg_items(id);
        }
        match id {
            "p-lt" => vec![(0, ui::t!("rp_multiple")), (1, ui::t!("rp_at_least")), (2, ui::t!("rp_exactly"))],
            "p-sp" => vec![(0, ui::t!("rp_none_paren")), (1, ui::t!("rp_first_line")), (2, ui::t!("rp_hanging"))],
            _ => Vec::new(),
        }
    }

    pub(crate) fn rp_current_item(&self, id: &str) -> u8 {
        if id.starts_with("d-") {
            return self.dlg_item(id);
        }
        let Some(p) = self.rp_para() else { return 0 };
        match id {
            "p-lt" => match self.rp_line_eff(&p).0 {
                Some((_, true)) => 2,
                Some((_, false)) => 1,
                None => 0,
            },
            _ => Self::rp_special_rule(&p),
        }
    }

    /// An event of the user: one step of undo of its own (the flag that says "this step took its
    /// checkpoint" is down before and after it, as `run_cmd` does)
    pub(crate) fn rp_pick(&mut self, id: &'static str, item: u8) {
        self.acted = false;
        self.rp_pick_inner(id, item);
        self.acted = false;
    }

    fn rp_pick_inner(&mut self, id: &'static str, item: u8) {
        if self.is_marked_doc() && self.md_off_id(id) {
            return;
        }
        self.rp_commit();
        self.rp_combo = None;
        if id.starts_with("d-") {
            self.dlg_pick(id, item);
            return;
        }
        match id {
            "p-lt" => {
                let size = self.size_now();
                self.para(move |p| match item {
                    0 => {
                        p.line_pt = None;
                        p.line_itta = true;
                        if p.line_spacing <= 0.0 {
                            p.line_spacing = 1.0;
                        }
                    }
                    r => {
                        // Euro-Office starts the other rules from the height the line has now
                        let now = p.line_pt.map(|(pt, _)| pt).unwrap_or((size * 1.2).max(1.0));
                        p.line_pt = Some((now, r == 2));
                    }
                });
            }
            "p-sp" => {
                // The first line indent starts at 1.25 cm, the value Euro-Office gives it
                let tw = (1.25 * CM_TW).round() as i32;
                self.para(move |p| {
                    p.first_line_chars = None;
                    p.ind_itta = true;
                    p.first_line_twips = match item {
                        0 => 0,
                        1 => tw,
                        _ => -tw,
                    };
                });
            }
            _ => {}
        }
    }

    // ---- colours -------------------------------------------------------------------------

    pub(crate) fn rp_colour_now(&self, id: &str) -> Option<String> {
        if id.starts_with("d-") {
            return self.dlg_colour(id).map(hex);
        }
        if id == "sh-fill" || id == "sh-line" {
            let sp = self.shape_sel.and_then(|i| self.doc.shapes.get(i))?;
            let c = if id == "sh-fill" { &sp.look.fill } else { &sp.look.line };
            return c.clone().map(|h| h.trim_start_matches('#').to_uppercase());
        }
        if id == "t-bc" {
            let (t, _, _) = self.rp_table()?;
            return t.borders.rgb[0].map(|c| format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]));
        }
        if id == "t-bg" {
            let (ti, row, col, _, _) = self.cursor_table()?;
            return self.doc.tables().nth(ti)?.rows.get(row)?.get(col)?.shade.clone();
        }
        self.rp_para().and_then(|p| p.shade)
    }

    pub(crate) fn rp_set_colour(&mut self, id: &'static str, colour: Option<u32>) {
        if self.is_marked_doc() && self.md_off_id(id) {
            return;
        }
        self.rp_commit();
        self.rp_combo = None;
        if id.starts_with("d-") {
            self.dlg_set_colour(id, colour);
            return;
        }
        if id == "sh-fill" || id == "sh-line" {
            if let Some(i) = self.shape_sel.filter(|&i| i < self.doc.shapes.len()) {
                self.checkpoint_always();
                let v = colour.map(hex);
                if id == "sh-fill" {
                    self.doc.shapes[i].look.fill = v;
                } else {
                    self.doc.shapes[i].look.line = v;
                }
                self.dirty = true;
                self.relayout_keep();
            }
            return;
        }
        if id == "t-bc" {
            let rgb = colour.map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8]);
            self.table_edit(move |t| t.borders.rgb = [rgb; 6]);
        } else if id == "t-bg" {
            self.cell(move |c| {
                c.shade = colour.map(hex);
                c.shade_itta = true;
            });
        } else {
            self.para(move |p| p.shade = colour.map(hex));
        }
    }

    // ---- buttons -------------------------------------------------------------------------

    /// The border buttons of the table panel set the edges of the cell the cursor is in
    pub(crate) fn rp_border(&mut self, which: &'static str) {
        self.rp_commit();
        // The inner lines are the table's lines between its rows and columns
        if matches!(which, "inner" | "innerv" | "innerh") {
            let Some((t, _, _)) = self.rp_table() else { return };
            let on = match which {
                "innerh" => !t.borders.inside_h,
                "innerv" => !t.borders.inside_v,
                _ => !(t.borders.inside_h && t.borders.inside_v),
            };
            self.table_edit(move |t| {
                if which != "innerv" {
                    t.borders.inside_h = on;
                }
                if which != "innerh" {
                    t.borders.inside_v = on;
                }
            });
            return;
        }
        let Some((t, row, col)) = self.rp_table() else { return };
        let (rows, cols) = (t.rows.len(), t.rows.iter().map(|r| r.len()).max().unwrap_or(0));
        let b = t.rows.get(row).and_then(|r| r.get(col)).map(|c| c.borders).unwrap_or_default();
        let tb = t.borders;
        let side = |own: Option<bool>, outer: bool, inner: bool| own.unwrap_or(if outer { tb.top || tb.left || tb.bottom || tb.right } else { inner });
        let _ = (rows, cols, side);
        let cur = |k: &str| -> bool {
            match k {
                "top" => b.top.unwrap_or(if row == 0 { tb.top } else { tb.inside_h }),
                "bottom" => b.bottom.unwrap_or(if row + 1 == rows { tb.bottom } else { tb.inside_h }),
                "left" => b.left.unwrap_or(if col == 0 { tb.left } else { tb.inside_v }),
                _ => b.right.unwrap_or(if col + 1 == cols { tb.right } else { tb.inside_v }),
            }
        };
        let (top, left, bottom, right) = (cur("top"), cur("left"), cur("bottom"), cur("right"));
        self.cell(move |c| {
            let set = |c: &mut typeset::Cellbox, t: Option<bool>, l: Option<bool>, bo: Option<bool>, r: Option<bool>| {
                if t.is_some() {
                    c.borders.top = t;
                }
                if l.is_some() {
                    c.borders.left = l;
                }
                if bo.is_some() {
                    c.borders.bottom = bo;
                }
                if r.is_some() {
                    c.borders.right = r;
                }
            };
            match which {
                "all" | "outer" => set(c, Some(true), Some(true), Some(true), Some(true)),
                "none" => set(c, Some(false), Some(false), Some(false), Some(false)),
                "top" => set(c, Some(!top), None, None, None),
                "left" => set(c, None, Some(!left), None, None),
                "bottom" => set(c, None, None, Some(!bottom), None),
                "right" => set(c, None, None, None, Some(!right)),
                _ => {}
            }
        });
    }

    /// The edges of the cell as the border buttons show them: top, left, bottom, right
    pub(crate) fn rp_cell_edges(&self) -> [bool; 4] {
        let Some((t, row, col)) = self.rp_table() else { return [false; 4] };
        let (rows, cols) = (t.rows.len(), t.rows.iter().map(|r| r.len()).max().unwrap_or(0));
        let b = t.rows.get(row).and_then(|r| r.get(col)).map(|c| c.borders).unwrap_or_default();
        let tb = t.borders;
        [
            b.top.unwrap_or(if row == 0 { tb.top } else { tb.inside_h }),
            b.left.unwrap_or(if col == 0 { tb.left } else { tb.inside_v }),
            b.bottom.unwrap_or(if row + 1 == rows { tb.bottom } else { tb.inside_h }),
            b.right.unwrap_or(if col + 1 == cols { tb.right } else { tb.inside_v }),
        ]
    }

    pub(crate) fn rp_distribute(&mut self, rows: bool) {
        self.rp_commit();
        self.table_edit(move |t| {
            if rows {
                let n = t.rows.len();
                let known: Vec<f32> = t.row_mm.iter().copied().filter(|v| *v > 0.0).collect();
                let each = if known.is_empty() { 8.0 } else { known.iter().sum::<f32>() / known.len() as f32 };
                t.row_mm = vec![each; n];
            } else {
                let n = t.rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
                let total: f32 = if t.col_mm.is_empty() { 150.0 } else { t.col_mm.iter().sum() };
                t.col_mm = vec![total / n as f32; n];
            }
        });
    }

    /// The width of the text area on the page, in mm
    pub(crate) fn rp_text_w_mm(&self) -> f32 {
        (self.pg.w_mm - self.pg.left_mm - self.pg.right_mm).max(20.0)
    }

    /// The picked picture or shape fitted to a size (mm). `keep` keeps the proportions
    pub(crate) fn rp_resize(&mut self, w: Option<f32>, h: Option<f32>) {
        let Some((kind, index)) = self.draw_sel else { return };
        let Some(b) = self.selection_box() else { return };
        let start = self.drawing_rect(&b);
        // The caller took the one step of Undo; each drop below takes one of its own, which are
        // dropped again so that the change is one step
        let steps = self.undo_stack.len();
        for (handle, size, now_ref) in [(3u8, w, start[2]), (5u8, h, start[3])] {
            let Some(size) = size else { continue };
            let start = match self.selection_box() {
                Some(b) => self.drawing_rect(&b),
                None => return,
            };
            let from = (0.0, 0.0);
            let d = size - now_ref;
            let now = if handle == 3 { (d, 0.0) } else { (0.0, d) };
            self.draw_drag = Some(DrawDrag { kind, index, grab: DrawGrab::Handle(handle), from, now, start });
            self.drawing_drop();
        }
        self.undo_stack.truncate(steps);
    }

    pub(crate) fn rp_press_pub(&mut self, id: &'static str) {
        self.rp_press(id);
    }

    pub(crate) fn rp_press(&mut self, id: &'static str) {
        if self.is_marked_doc() && self.md_off_id(id) {
            return;
        }
        self.rp_commit();
        self.rp_combo = None;
        if id.starts_with("d-") {
            self.dlg_toggle(id);
            return;
        }
        match id {
            "t-dist-rows" => self.rp_distribute(true),
            "t-dist-cols" => self.rp_distribute(false),
            "t-row-above" => self.table_add_row(false),
            "t-row-below" => self.table_add_row(true),
            "t-col-left" => self.table_add_col(false),
            "t-col-right" => self.table_add_col(true),
            "t-del-row" => self.table_del_row(),
            "t-del-col" => self.table_del_col(),
            "t-del-table" => self.table_delete(),
            "t-b-all" | "t-b-none" | "t-b-outer" | "t-b-top" | "t-b-left" | "t-b-bottom" | "t-b-right" | "t-b-inner" | "t-b-innerv" | "t-b-innerh" => {
                self.rp_border(&id[4..]);
            }
            "i-actual" => self.picture_actual_size(),
            "i-replace" => self.picture_replace_from_file(),
            "i-fit" => {
                let Some(b) = self.selection_box() else { return };
                let w = self.rp_text_w_mm();
                let k = if b.w_mm > 0.0 { w / b.w_mm } else { 1.0 };
                self.drawing_checkpoint();
                self.rp_resize(Some(w), Some(b.h_mm * k));
            }
            "i-wrap-inline" => self.wrap_choose("inline"),
            "i-wrap-square" => self.wrap_choose("square"),
            "i-wrap-tight" => self.wrap_choose("tight"),
            "i-wrap-through" => self.wrap_choose("through"),
            "i-wrap-topbottom" => self.wrap_choose("topbottom"),
            "i-wrap-infront" => self.wrap_choose("infront"),
            "i-wrap-behind" => self.wrap_choose("behind"),
            "adv-p" => self.dlg_open_para(),
            "adv-t" => self.dlg_open_table(),
            "adv-i" => self.dlg_open_image(),
            "p-equation" => {}
            _ => {}
        }
    }

    // ---- drawing of the controls ---------------------------------------------------------

    /// A number field: the value (or the typed text), and the two arrows. It is the shared
    /// spinner (`ui::controls`); a press on its text opens it for typing
    pub(crate) fn rp_spin(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, w: Option<f32>) -> gpui::Div {
        let editing = self.rp_field == Some(id);
        let mut shown = if editing { self.rp_ed.text().to_string() } else { self.rp_value_text(id) };
        if editing {
            let at = self.rp_ed.cursor().min(shown.len());
            shown.insert(at, '|');
        }
        let d = ui::controls::spinner(
            SharedString::from(format!("rps-{id}")),
            shown,
            editing,
            &look.c,
            look.us,
            cx,
            move |t: &mut Writer, up, _cx| t.rp_step(id, if up { 1.0 } else { -1.0 }),
        )
        .cursor_text()
        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
            t.rp_begin(id);
            cx.notify()
        }));
        match w {
            Some(w) => d.w(px(look.us * w)),
            None => d.flex_1().min_w(px(0.0)),
        }
    }

    /// A drop-down: the item now, and the list below it while it is open
    pub(crate) fn rp_combo_box(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, w: Option<f32>) -> gpui::Div {
        self.rp_combo_box_h(cx, look, id, w, ui::theme::size::CONTROL_H)
    }

    /// [`Self::rp_combo_box`] with the box `h` px high (the margins dialog's are 24 px)
    pub(crate) fn rp_combo_box_h(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, w: Option<f32>, h: f32) -> gpui::Div {
        let items = Self::rp_items(id);
        let now = self.rp_current_item(id);
        let text = items.iter().find(|(k, _)| *k == now).map(|(_, l)| *l).unwrap_or("");
        let open = self.rp_combo == Some(id);
        let c = look.c;
        let us = look.us;
        let mut col = div().flex().flex_col().relative();
        col = match w {
            Some(w) => col.w(px(us * w)),
            None => col.flex_1().min_w(px(0.0)),
        };
        col = col.child(ui::controls::combo(
            SharedString::from(format!("rpc-{id}")),
            text.to_string(),
            open,
            true,
            &c,
            us,
            cx,
            move |t: &mut Writer, _cx| {
                t.rp_commit();
                t.rp_combo = if t.rp_combo == Some(id) { None } else { Some(id) };
            },
        ).h(px(us * h)));
        if open {
            // The list floats over what is below the box and scrolls when it is long, as Euro-Office's
            let mut list = div().id(SharedString::from(format!("rpl-{id}"))).flex().flex_col().w_full().max_h(px(us * 208.0)).overflow_y_scroll().occlude().on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .border_1().border_color(c.control_border).rounded(px(2.0)).bg(c.toolbar);
            for (k, label) in items {
                list = list.child(div().id(SharedString::from(format!("rpi-{id}-{k}"))).h(px(us * 22.0)).px(px(us * 6.0)).flex().items_center()
                    .text_size(px(us * 11.0)).text_color(c.text).cursor_pointer()
                    .bg(if k == now { c.pressed } else { c.toolbar })
                    .hover(move |s| s.bg(c.hover))
                    .child(SharedString::from(label.to_string()))
                    // Taken at the press and kept from what is below the list
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
                        cx.stop_propagation();
                        t.rp_pick(id, k);
                        cx.notify()
                    })));
            }
            col = col.child(gpui::deferred(div().absolute().left(px(0.0)).top(px(us * (h + 2.0))).w_full().child(list)).with_priority(2));
        }
        col
    }

    /// A check box with its label
    pub(crate) fn rp_check(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, label: &str) -> gpui::Stateful<gpui::Div> {
        let on = self.rp_checked(id);
        let c = look.c;
        let us = look.us;
        div().id(SharedString::from(format!("rpk-{id}"))).flex().flex_row().items_start().gap(px(us * 6.0)).cursor_pointer()
            .child(div().flex_none().mt(px(us * 1.0)).child(ui::controls::check_box(on, true, &c, us)))
            .child(div().flex_1().min_w(px(0.0)).text_size(px(us * 11.0)).text_color(c.text).child(SharedString::from(label.to_string())))
            .on_click(cx.listener(move |t, _, _, cx| {
                t.rp_toggle(id);
                cx.notify()
            }))
    }

    /// The link "Show advanced settings" at the foot of a panel
    pub(crate) fn rp_advanced_link(&self, cx: &mut Context<Self>, look: &Look, id: &'static str) -> gpui::Div {
        let c = look.c;
        let us = look.us;
        div().w_full().flex().justify_center().mt(px(us * 4.0)).child(
            ui::controls::link(SharedString::from(format!("rpa-{id}")), ui::t!("rp_show_advanced"), &c).text_size(px(us * 11.0))
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.rp_press(id);
                    cx.notify()
                })))
    }

    /// A radio button with its label (the number of the group is in the id: `d-dir-1`)
    pub(crate) fn rp_radio(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, label: &str) -> gpui::Stateful<gpui::Div> {
        let on = self.rp_checked(id);
        let c = look.c;
        let us = look.us;
        div().id(SharedString::from(format!("rpr-{id}"))).flex().flex_row().items_center().gap(px(us * 6.0)).cursor_pointer()
            .child(ui::controls::radio(on, true, &c, us))
            .child(div().text_size(px(us * 11.0)).text_color(c.text).child(SharedString::from(label.to_string())))
            .on_click(cx.listener(move |t, _, _, cx| {
                t.rp_toggle(id);
                cx.notify()
            }))
    }

    /// A text field of a dialog (`s-…`): the text, and the caret while it is typed in
    pub(crate) fn rp_text_field(&self, cx: &mut Context<Self>, look: &Look, id: &'static str) -> gpui::Div {
        self.rp_text_field_ph(cx, look, id, "")
    }

    /// [`Self::rp_text_field`] that shows `placeholder` in grey while the field is empty and not typed in
    pub(crate) fn rp_text_field_ph(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, placeholder: &str) -> gpui::Div {
        let editing = self.rp_field == Some(id);
        let raw = if editing { self.rp_ed.text().to_string() } else { self.dlg_text_value(id) };
        let empty = raw.is_empty();
        let mut shown = raw;
        if editing && !empty {
            let at = self.rp_ed.cursor().min(shown.len());
            shown.insert(at, '|');
        }
        let c = look.c;
        let us = look.us;
        let inner = div().id(SharedString::from(format!("rpt-{id}"))).flex_1().min_w(px(0.0)).h_full().px(px(us * 4.0))
            .flex().flex_row().items_center().text_size(px(us * 11.0)).text_color(c.text).cursor_text().overflow_hidden().whitespace_nowrap()
            .on_click(cx.listener(move |t, _, _, cx| {
                t.rp_begin(id);
                cx.notify()
            }));
        // An empty field shows the hint in grey, with the caret in front of it while it has the focus
        let inner = if empty {
            inner.children(editing.then(|| div().flex_none().w(px(1.0)).h(px(us * 14.0)).bg(c.text)))
                .child(div().text_color(c.text3).child(SharedString::from(placeholder.to_string())))
        } else {
            inner.child(SharedString::from(shown))
        };
        look.frame(None, editing).w_full().child(inner)
    }

    /// A button with a text, as wide as its text (or the whole row)
    pub(crate) fn rp_button(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, label: &str, full: bool) -> gpui::Stateful<gpui::Div> {
        let c = look.c;
        let us = look.us;
        let d = div().id(SharedString::from(format!("rpb-{id}"))).h(px(us * 22.0)).px(px(us * 10.0)).flex().items_center().justify_center()
            .border_1().border_color(c.control_border).rounded(px(4.0)).text_size(px(us * 11.0)).text_color(c.text)
            .cursor_pointer().hover(move |s| s.bg(c.hover)).child(SharedString::from(label.to_string()));
        let d = if full { d.w_full() } else { d };
        d.on_click(cx.listener(move |t, _, _, cx| {
            t.rp_press(id);
            cx.notify()
        }))
    }

    /// A small square button with an icon-like child (the border buttons)
    pub(crate) fn rp_tool(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, glyph: gpui::Div, on: bool, tip: &str) -> gpui::Stateful<gpui::Div> {
        let c = look.c;
        let us = look.us;
        let tip = tip.to_string();
        div().id(SharedString::from(format!("rpt-{id}"))).w(px(us * 24.0)).h(px(us * 24.0)).flex().items_center().justify_center()
            .rounded(px(2.0)).cursor_pointer().bg(if on { c.pressed } else { gpui::transparent_black().into() })
            .hover(move |s| s.bg(c.hover))
            .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(tip.clone().into(), us)).into())
            .tooltip_show_delay(std::time::Duration::from_millis(150))
            .child(glyph)
            .on_click(cx.listener(move |t, _, _, cx| {
                t.rp_press(id);
                cx.notify()
            }))
    }

    /// An un-boxed 20 px icon button of Euro-Office's set (the border buttons of the table
    /// panel): no frame at rest, a grey ground when hovered or on
    pub(crate) fn rp_icon_tool(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, icon: &'static str, on: bool, tip: &str) -> gpui::Stateful<gpui::Div> {
        let c = look.c;
        let us = look.us;
        let tip = tip.to_string();
        let dark = c.toolbar.r + c.toolbar.g + c.toolbar.b < 1.5;
        let pic = if ui::icon_has_colour(icon) {
            gpui::img(SharedString::from(format!("icons/{}/{icon}.svg", if dark { "cd" } else { "cl" }))).size(px(us * 20.0)).flex_none().into_any_element()
        } else {
            gpui::svg().path(SharedString::from(format!("icons/{icon}.svg"))).size(px(us * 20.0)).flex_none().text_color(c.icon).into_any_element()
        };
        div().id(SharedString::from(format!("rpt-{id}"))).w(px(us * 24.0)).h(px(us * 24.0)).flex().items_center().justify_center()
            .rounded(px(2.0)).cursor_pointer()
            .bg(if on { c.pressed } else { gpui::transparent_black().into() })
            .hover(move |s| s.bg(c.hover))
            .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(tip.clone().into(), us)).into())
            .tooltip_show_delay(std::time::Duration::from_millis(150))
            .child(pic)
            .on_click(cx.listener(move |t, _, _, cx| {
                t.rp_press(id);
                cx.notify()
            }))
    }

    /// A colour button with the palette under it while it is open
    pub(crate) fn rp_colour_button(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, label: &str) -> gpui::Div {
        self.rp_colour_button_at(cx, look, id, label, false, None)
    }

    /// `label_first` puts the label before the swatch (Euro-Office's "色" next to the line style
    /// box); `lead` is a control that stands before them in the same row
    pub(crate) fn rp_colour_button_at(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, label: &str, label_first: bool, lead: Option<gpui::Div>) -> gpui::Div {
        let c = look.c;
        let us = look.us;
        let now = self.rp_colour_now(id);
        let open = self.rp_combo == Some(id);
        let sw_w = if label_first { 26.0 } else { 16.0 };
        let swatch = match now.as_deref().and_then(|h| u32::from_str_radix(h, 16).ok()) {
            Some(v) => div().w(px(us * sw_w)).h(px(us * 16.0)).bg(rgb(v)).border_1().border_color(c.control_border),
            // Automatic line colour is drawn black, as Euro-Office does
            None if id == "t-bc" => div().w(px(us * sw_w)).h(px(us * 16.0)).bg(rgb(0x000000)).border_1().border_color(c.control_border),
            // No fill: white with a red diagonal, as Euro-Office draws it
            None => div().w(px(us * sw_w)).h(px(us * 16.0)).bg(crate::dk::lc(0xFFFFFF)).border_1().border_color(c.control_border)
                .flex().items_center().justify_center().text_size(px(us * 14.0)).text_color(rgb(0xFF0000)).child("\u{2571}"),
        };
        let button = div().id(SharedString::from(format!("rpcol-{id}"))).h(px(us * 22.0)).px(px(us * 4.0)).flex().items_center().gap(px(us * 4.0))
            .border_1().rounded(px(2.0)).cursor_pointer()
            .border_color(if open { c.primary } else { c.control_border }).bg(c.toolbar)
            .child(swatch)
            .child(div().text_size(px(us * 8.0)).text_color(c.text2).child("\u{25BE}"))
            .on_click(cx.listener(move |t, _, _, cx| {
                t.rp_commit();
                t.rp_combo = if t.rp_combo == Some(id) { None } else { Some(id) };
                cx.notify()
            }));
        let mut row = div().flex().flex_row().items_center().gap(px(us * 6.0)).children(lead);
        row = if label_first {
            row.child(look.label(label)).child(button)
        } else {
            row.child(button).child(look.label(label))
        };
        let mut col = div().flex().flex_col().gap(px(us * 4.0)).child(row);
        if open {
            col = col.child(self.rp_palette(cx, look, id, now.clone()));
        }
        col
    }

    // ---- the panels ----------------------------------------------------------------------

    pub(crate) fn rp_paragraph(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let us = look.us;
        let g = px(us * 4.0);
        let mut d = div().flex().flex_col().gap(px(us * 6.0));
        // Line spacing
        d = d.child(look.header(ui::t!("rp_line_spacing")));
        d = d.child(div().flex().flex_row().gap(px(us * 6.0))
            .child(self.rp_combo_box(cx, look, "p-lt", Some(86.0)))
            .child(self.rp_spin(cx, look, "p-ls", None)));
        // Paragraph spacing
        d = d.child(look.header(ui::t!("rp_paragraph_spacing")).mt(px(us * 4.0)));
        d = d.child(div().flex().flex_row().gap(px(us * 6.0))
            .child(div().flex().flex_col().flex_1().min_w(px(0.0)).gap(g)
                .child(look.label(ui::t!("rp_before")))
                .child(self.rp_spin(cx, look, "p-sb", None)))
            .child(div().flex().flex_col().flex_1().min_w(px(0.0)).gap(g)
                .child(look.label(ui::t!("rp_after")))
                .child(self.rp_spin(cx, look, "p-sa", None))));
        d = d.child(self.rp_check(cx, look, "p-same", ui::t!("rp_same_style")));
        d = d.child(look.sep());
        // Indents
        d = d.child(look.header(ui::t!("rp_indents")));
        d = d.child(div().flex().flex_row().gap(px(us * 6.0))
            .child(div().flex().flex_col().flex_1().min_w(px(0.0)).gap(g)
                .child(look.label(ui::t!("rp_left")))
                .child(self.rp_spin(cx, look, "p-il", None)))
            .child(div().flex().flex_col().flex_1().min_w(px(0.0)).gap(g)
                .child(look.label(ui::t!("rp_right")))
                .child(self.rp_spin(cx, look, "p-ir", None))));
        d = d.child(look.label(ui::t!("rp_special")));
        d = d.child(div().flex().flex_row().gap(px(us * 6.0))
            .child(self.rp_combo_box(cx, look, "p-sp", None))
            .child(self.rp_spin(cx, look, "p-isp", None)));
        d = d.child(look.sep());
        d = d.child(self.rp_colour_button(cx, look, "p-bg", ui::t!("rp_back_colour")));
        d = d.child(look.sep());
        d = d.child(self.rp_advanced_link(cx, look, "adv-p"));
        // Ours only: an equation in the paragraph can be edited
        if let Some(p) = self.rp_para() {
            let tex = p.images.iter().chain(p.images_new.iter()).find_map(|im| im.tex.clone());
            if let Some(tex) = tex {
                d = d.child(look.sep());
                d = d.child(look.header(ui::t!("formula_2")));
                d = d.child(look.label(&tex));
                d = d.child(self.rp_button_with(cx, look, "p-equation", ui::t!("edit_equation"), tex));
            }
        }
        d
    }

    /// The button that opens the equation of the paragraph for editing
    pub(crate) fn rp_button_with(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, label: &str, tex: String) -> gpui::Stateful<gpui::Div> {
        let c = look.c;
        let us = look.us;
        div().id(SharedString::from(format!("rpb-{id}"))).h(px(us * 22.0)).px(px(us * 10.0)).flex().items_center().justify_center()
            .border_1().border_color(c.control_border).rounded(px(2.0)).text_size(px(us * 11.0)).text_color(c.text)
            .cursor_pointer().hover(move |s| s.bg(c.hover)).child(SharedString::from(label.to_string()))
            .on_click(cx.listener(move |t, _, _, cx| {
                t.eq_ed = Editor::new(&tex);
                t.eq_open = true;
                t.status = ui::t!("editing_equation_enter_re").into();
                cx.notify()
            }))
    }

    pub(crate) fn rp_table_panel(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let us = look.us;
        let md = self.is_marked_doc();
        // In a Markdown document the fields that Markdown cannot write are grey
        let off = |el: gpui::Div, on: bool| if on { self.rp_off(look, el) } else { el };
        let mut d = div().flex().flex_col().gap(px(us * 6.0));
        // Rows and columns
        let mut top = div().flex().flex_col().gap(px(us * 6.0));
        top = top.child(div().flex().flex_row().gap(px(us * 6.0))
            .child(div().flex().flex_col().flex_1().min_w(px(0.0)).gap(px(us * 6.0))
                .child(look.header(ui::t!("rp_rows")))
                .child(self.rp_check(cx, look, "t-header", ui::t!("rp_t_header")))
                .child(self.rp_check(cx, look, "t-total", ui::t!("rp_t_total")))
                .child(self.rp_check(cx, look, "t-banded", ui::t!("rp_t_banded"))))
            .child(div().flex().flex_col().flex_1().min_w(px(0.0)).gap(px(us * 6.0))
                .child(look.header(ui::t!("rp_columns")))
                .child(self.rp_check(cx, look, "t-first", ui::t!("rp_t_first")))
                .child(self.rp_check(cx, look, "t-last", ui::t!("rp_t_last")))
                .child(self.rp_check(cx, look, "t-colband", ui::t!("rp_t_banded")))));
        top = top.child(look.sep());
        // Borders: the buttons set the edges of the cell the cursor is in
        let [e_top, e_left, e_bottom, e_right] = self.rp_cell_edges();
        top = top.child(look.header(ui::t!("rp_borders")));
        // The width and the colour of the table's lines (the model keeps them for the whole table)
        // As Euro-Office: the line size box, then "色" and the swatch, in one row
        let size_box = self.rp_spin(cx, look, "t-bw", Some(93.0));
        top = top.child(self.rp_colour_button_at(cx, look, "t-bc", ui::t!("rp_border_colour"), true, Some(size_box)));
        top = top.child(look.label(ui::t!("rp_select_borders")));
        let all = e_top && e_left && e_bottom && e_right;
        let none = !(e_top || e_left || e_bottom || e_right);
        // The ten buttons of Euro-Office, in its order: all, none, inner, outer; then left, inner
        // vertical, right, top, inner horizontal, bottom
        let (ih, iv) = self.rp_table().map(|(t, _, _)| (t.borders.inside_h, t.borders.inside_v)).unwrap_or_default();
        top = top.child(div().flex().flex_row().gap(px(us * 4.0))
            .child(self.rp_icon_tool(cx, look, "t-b-all", "border-all", all, ui::t!("rp_tip_all")))
            .child(self.rp_icon_tool(cx, look, "t-b-none", "border-no", none, ui::t!("rp_tip_none")))
            .child(self.rp_icon_tool(cx, look, "t-b-inner", "border-inside", ih && iv, ui::t!("rp_tip_inner")))
            .child(self.rp_icon_tool(cx, look, "t-b-outer", "border-out", all, ui::t!("rp_tip_outer"))));
        top = top.child(div().flex().flex_row().gap(px(us * 4.0)).mt(px(us * 4.0))
            .child(self.rp_icon_tool(cx, look, "t-b-left", "border-left", e_left, ui::t!("rp_tip_left")))
            .child(self.rp_icon_tool(cx, look, "t-b-innerv", "border-insidevert", iv, ui::t!("rp_tip_inner_vert")))
            .child(self.rp_icon_tool(cx, look, "t-b-right", "border-right", e_right, ui::t!("rp_tip_right")))
            .child(self.rp_icon_tool(cx, look, "t-b-top", "border-top", e_top, ui::t!("rp_tip_top")))
            .child(self.rp_icon_tool(cx, look, "t-b-innerh", "border-insidehor", ih, ui::t!("rp_tip_inner_hor")))
            .child(self.rp_icon_tool(cx, look, "t-b-bottom", "border-bottom", e_bottom, ui::t!("rp_tip_bottom"))));
        top = top.child(self.rp_colour_button(cx, look, "t-bg", ui::t!("rp_back_colour")));
        top = top.child(look.sep());
        d = d.child(off(top, md));
        // Rows and columns of the cell
        let c = look.c;
        let menu_open = self.rp_combo == Some("t-edit");
        d = d.child(div().flex().flex_col().gap(px(us * 2.0))
            .child(div().id("rpb-t-edit").h(px(us * 24.0)).px(px(us * 2.0)).flex().items_center().gap(px(us * 6.0))
                .text_size(px(us * 11.0)).text_color(c.text).cursor_pointer().hover(move |s| s.bg(c.hover))
                .child(border_glyph(look, [true; 6]))
                .child(ui::t!("rp_rows_columns"))
                .child(div().text_size(px(us * 8.0)).text_color(c.text2).child("\u{25BE}"))
                .on_click(cx.listener(|t, _, _, cx| {
                    t.rp_commit();
                    t.rp_combo = if t.rp_combo == Some("t-edit") { None } else { Some("t-edit") };
                    cx.notify()
                }))));
        if menu_open {
            let mut list = div().flex().flex_col().border_1().border_color(c.control_border).rounded(px(2.0)).bg(c.toolbar);
            for (id, label) in [
                ("t-row-above", ui::t!("rp_insert_row_above")),
                ("t-row-below", ui::t!("rp_insert_row_below")),
                ("t-col-left", ui::t!("rp_insert_col_left")),
                ("t-col-right", ui::t!("rp_insert_col_right")),
                ("t-del-row", ui::t!("rp_delete_row")),
                ("t-del-col", ui::t!("rp_delete_col")),
                ("t-del-table", ui::t!("rp_delete_table")),
            ] {
                list = list.child(div().id(SharedString::from(format!("rpm-{id}"))).h(px(us * 22.0)).px(px(us * 8.0)).flex().items_center()
                    .text_size(px(us * 11.0)).text_color(c.text).cursor_pointer().hover(move |s| s.bg(c.hover))
                    .child(SharedString::from(label.to_string()))
                    .on_click(cx.listener(move |t, _, _, cx| {
                        t.rp_press(id);
                        cx.notify()
                    })));
            }
            d = d.child(list);
        }
        d = d.child(look.sep());
        // Cell size
        let mut rest = div().flex().flex_col().gap(px(us * 6.0));
        rest = rest.child(look.header(ui::t!("rp_cell_size")));
        let tool = |t: &Self, cx: &mut Context<Self>, id: &'static str, vertical: bool, tip: &str| {
            let glyph = div().relative().w(px(us * 14.0)).h(px(us * 14.0))
                .child(div().absolute().left(px(0.0)).top(px(0.0)).w(px(us * 14.0)).h(px(us * 14.0)).border_1().border_color(look.c.icon))
                .child(if vertical {
                    div().absolute().left(px(us * 6.5)).top(px(0.0)).w(px(us * 1.0)).h(px(us * 14.0)).bg(look.c.icon)
                } else {
                    div().absolute().left(px(0.0)).top(px(us * 6.5)).w(px(us * 14.0)).h(px(us * 1.0)).bg(look.c.icon)
                });
            t.rp_tool(cx, look, id, glyph, false, tip)
        };
        rest = rest.child(div().flex().flex_row().items_center().gap(px(us * 6.0))
            .child(div().flex_1().min_w(px(0.0)).child(look.label(ui::t!("rp_height"))))
            .child(self.rp_spin(cx, look, "t-h", Some(84.0)))
            .child(tool(self, cx, "t-dist-rows", false, ui::t!("rp_distribute_rows"))));
        rest = rest.child(div().flex().flex_row().items_center().gap(px(us * 6.0))
            .child(div().flex_1().min_w(px(0.0)).child(look.label(ui::t!("rp_width"))))
            .child(self.rp_spin(cx, look, "t-w", Some(84.0)))
            .child(tool(self, cx, "t-dist-cols", true, ui::t!("rp_distribute_cols"))));
        rest = rest.child(self.rp_check(cx, look, "t-autofit", ui::t!("rp_autofit")));
        rest = rest.child(look.sep());
        rest = rest.child(self.rp_check(cx, look, "t-repeat", ui::t!("rp_repeat_row")));
        rest = rest.child(look.sep());
        rest = rest.child(self.rp_advanced_link(cx, look, "adv-t"));
        d = d.child(off(rest, md));
        d
    }


    /// The width and the height of the selected drawing as number fields (the picture keeps its
    /// proportions)
    fn rp_drawing_size(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let us = look.us;
        let mut d = div().flex().flex_col().gap(px(us * 6.0));
        d = d.child(look.header(ui::t!("rp_size")));
        d = d.child(div().flex().flex_row().items_center().gap(px(us * 6.0))
            .child(div().flex_1().min_w(px(0.0)).child(look.label(ui::t!("rp_width"))))
            .child(self.rp_spin(cx, look, "i-w", Some(84.0))));
        d = d.child(div().flex().flex_row().items_center().gap(px(us * 6.0))
            .child(div().flex_1().min_w(px(0.0)).child(look.label(ui::t!("rp_height"))))
            .child(self.rp_spin(cx, look, "i-h", Some(84.0))));
        d
    }

    /// Euro-Office's "Wrapping Style": a button for each style, the one the drawing has is pressed
    fn rp_wrap_style(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let us = look.us;
        let now = self.wrap_now();
        let item = |this: &Self, cx: &mut Context<Self>, id: &'static str, key: &'static str, icon: &'static str, label: &str| {
            this.rp_icon_tool(cx, look, id, icon, now == Some(key), label)
        };
        let row1 = div().flex().flex_row().items_center().gap(px(us * 4.0))
            .child(item(self, cx, "i-wrap-inline", "inline", "wrap-inline", ui::t!("wrap_inline")))
            .child(item(self, cx, "i-wrap-square", "square", "wrap-square", ui::t!("wrap_square")))
            .child(item(self, cx, "i-wrap-tight", "tight", "wrap-tight", ui::t!("wrap_tight")))
            .child(item(self, cx, "i-wrap-through", "through", "wrap-through", ui::t!("wrap_through")));
        let row2 = div().flex().flex_row().items_center().gap(px(us * 4.0))
            .child(item(self, cx, "i-wrap-topbottom", "topbottom", "wrap-topbottom", ui::t!("wrap_topbottom")))
            .child(item(self, cx, "i-wrap-infront", "infront", "wrap-infront", ui::t!("wrap_infront")))
            .child(item(self, cx, "i-wrap-behind", "behind", "wrap-behind", ui::t!("wrap_behind")));
        div().flex().flex_col().gap(px(us * 6.0)).child(look.header(ui::t!("rp_wrap_style"))).child(row1).child(row2)
    }

    pub(crate) fn rp_image_panel(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let us = look.us;
        // As Euro-Office: the size is one line of text (the advanced dialog edits it)
        let mut d = div().flex().flex_col().gap(px(us * 6.0));
        d = d.child(look.header(ui::t!("rp_size")));
        d = d.child(div().flex().flex_row().justify_between().gap(px(us * 6.0))
            .child(look.label(&format!("{}: {}", ui::t!("rp_width"), self.rp_value_text("i-w"))))
            .child(look.label(&format!("{}: {}", ui::t!("rp_height"), self.rp_value_text("i-h")))));
        d = d.child(div().flex().flex_row().child(self.rp_button(cx, look, "i-actual", ui::t!("cp_actual_size"), false)));
        d = d.child(div().flex().flex_row().child(self.rp_button(cx, look, "i-fit", ui::t!("rp_fit_margins"), false)));
        d = d.child(look.sep());
        d = d.child(self.rp_wrap_style(cx, look));
        d = d.child(look.sep());
        d = d.child(div().flex().flex_row().child(self.rp_button(cx, look, "i-replace", ui::t!("rp_replace_image"), true)));
        d = d.child(look.sep());
        d = d.child(self.rp_advanced_link(cx, look, "adv-i"));
        let _ = us;
        // Markdown writes the file of a picture and its description, not its size
        if self.is_marked_doc() {
            return self.rp_off(look, d);
        }
        d
    }

    pub(crate) fn rp_shape_panel(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let mut d = self.rp_drawing_size(cx, look);
        let us = look.us;
        if self.draw_sel.is_none() && self.shape_sel.is_some() {
            // A page-anchored shape: fill and line, as Euro-Office's shape settings
            d = d.child(look.sep());
            d = d.child(look.header(ui::t!("rp_shape_fill")));
            d = d.child(self.rp_colour_button(cx, look, "sh-fill", ui::t!("rp_border_colour")));
            d = d.child(look.sep());
            d = d.child(look.header(ui::t!("rp_shape_line")));
            d = d.child(div().flex().flex_row().items_center().gap(px(us * 6.0))
                .child(div().flex_1().min_w(px(0.0)).child(look.label(ui::t!("rp_size"))))
                .child(self.rp_spin(cx, look, "sh-lw", Some(84.0))));
            d = d.child(self.rp_colour_button(cx, look, "sh-line", ui::t!("rp_border_colour")));
        }
        // The advanced dialog works on anchored drawings only, not on page-anchored shapes
        if self.draw_sel.is_some() {
            d = d.child(look.sep());
            d = d.child(self.rp_wrap_style(cx, look));
            d = d.child(look.sep());
            d = d.child(self.rp_advanced_link(cx, look, "adv-i"));
        }
        d
    }

    /// One icon button of a strip of icons (the right panel's and the left panel's). The box of
    /// the button is noted for the tools that press it
    pub(crate) fn rail_button(&self, look: &Look, id: &'static str, icon: &'static str, tip: String, on: bool, enabled: bool) -> gpui::Stateful<gpui::Div> {
        let c = look.c;
        let us = look.us;
        let boxes = self.btn_box.clone();
        let key: &'static str = match id {
            "rf-here" => "@rf-here",
            "rf-style" => "@rf-style",
            "rf-files" => "@rf-files",
            "nf-head" => "@nf-head",
            "nf-cmt" => "@nf-cmt",
            "nf-find" => "@nf-find",
            _ => "@rail",
        };
        div().id(SharedString::from(id))
            .relative()
            .child(gpui::canvas(
                move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                    boxes.borrow_mut().insert(key, (
                        f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height),
                    ));
                },
                |_, _: (), _, _| {},
            ).absolute().size_full())
            .w(px(us * 28.0)).h(px(us * 24.0)).rounded(px(us * 4.0)).flex().items_center().justify_center()
            .bg(if on { c.pressed } else { gpui::transparent_black().into() })
            .when(enabled, |s| s.cursor_pointer().hover(move |s| s.bg(c.hover)))
            .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(tip.clone().into(), us)).into())
            .tooltip_show_delay(std::time::Duration::from_millis(150))
            .child(gpui::svg().path(SharedString::from(format!("icons/{icon}.svg"))).size(px(us * 24.0))
                .text_color(c.icon).opacity(if enabled { 1.0 } else { c.disabled_opacity }))
    }

    /// The icon strip at the right edge. `shown` is the kind whose panel is drawn, or None when
    /// the panel of the styles or of the files is
    pub(crate) fn rp_rail(&self, cx: &mut Context<Self>, look: &Look, shown: Option<RpKind>) -> gpui::Div {
        let c = look.c;
        let us = look.us;
        let mut rail = div().flex_none().w(px(us * 34.0)).h_full().flex().flex_col().items_center().gap(px(us * 10.0)).py(px(us * 12.0));
        let btn = |id: &'static str, icon: &'static str, tip: String, on: bool, enabled: bool| self.rail_button(look, id, icon, tip, on, enabled);
        for k in RpKind::ALL {
            let enabled = self.rp_available(k);
            let tip = match k {
                RpKind::Paragraph if self.is_html_doc() => "HTML",
                RpKind::Paragraph if self.is_md_doc() => ui::t!("md_panel"),
                RpKind::Paragraph => ui::t!("rp_paragraph_settings"),
                RpKind::Table => ui::t!("rp_table_settings"),
                RpKind::Image => ui::t!("rp_image_settings"),
                RpKind::Shape => ui::t!("rp_shape_settings"),
                RpKind::Chart => ui::t!("rp_chart_settings"),
            };
            let b = btn(k.id(), k.icon(), tip.to_string(), shown == Some(k), enabled);
            rail = rail.child(if enabled {
                b.on_click(cx.listener(move |t, _, _, cx| {
                    t.rp_press_icon(k);
                    cx.notify()
                }))
            } else {
                b
            });
        }
        // Ours only: below the icons of Euro-Office
        rail = rail.child(div().w(px(us * 20.0)).h(px(1.0)).bg(c.divider).my(px(us * 4.0)));
        if self.native {
            rail = rail.child(btn("rf-style", "styles", ui::t!("styles_edit_template").to_string(), self.rp_tab == 2, true)
                .on_click(cx.listener(|t, _, _, cx| { t.rp_commit(); t.rp_folded = !t.rp_folded && t.rp_tab == 2; t.rp_tab = 2; cx.notify() })));
        }
        // Not in a part: the program that holds the control owns the files
        if self.part.is_none() {
            rail = rail.child(btn("rf-files", "py-folder", ui::t!("files_what_folder").to_string(), self.rp_tab == 3, true)
                .on_click(cx.listener(|t, _, _, cx| { t.rp_commit(); t.rp_folded = !t.rp_folded && t.rp_tab == 3; t.rp_tab = 3; cx.notify() })));
        }
        rail
    }

    /// The whole right panel for the settings of the selection (`rp_tab` 0): the panel of the kind
    /// and the strip of icons
    pub(crate) fn rp_selection_panel(&mut self, dk: bool, cx: &mut Context<Self>) -> gpui::Div {
        let look = self.rp_look(dk);
        let kind = self.rp_kind_shown();
        let body = match kind {
            RpKind::Paragraph if self.is_marked_doc() => self.rp_markdown(cx, &look),
            RpKind::Paragraph => self.rp_paragraph(cx, &look),
            RpKind::Table => self.rp_table_panel(cx, &look),
            RpKind::Image => self.rp_image_panel(cx, &look),
            RpKind::Shape => self.rp_shape_panel(cx, &look),
            RpKind::Chart => div(),
        };
        self.rp_drawn.set(9);
        let rail = self.rp_rail(cx, &look, Some(kind));
        self.rp_frame(&look, body.into_any_element(), rail, false)
    }

    /// The colours and the scale of the panel
    pub(crate) fn rp_look(&self, dk: bool) -> Look {
        Look { c: ui::theme::chrome(dk, ui::theme::App::Doc), us: self.ui_scale }
    }

    /// The card of the panel beside the strip of icons. `focus` draws the edge of the card in the
    /// colour of the focus (the file list takes the arrow keys)
    pub(crate) fn rp_frame(&self, look: &Look, body: gpui::AnyElement, rail: gpui::Div, focus: bool) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        if self.rp_folded {
            return div().flex_none().w(px(self.rp_width())).h_full().flex().flex_row().bg(c.pane).py(px(us * 4.0)).pr(px(us * 2.0))
                .child(rail);
        }
        div().flex_none().w(px(crate::panels::RP_PANEL_W)).h_full().flex().flex_row().bg(c.pane).py(px(us * 4.0)).pr(px(us * 2.0))
            .child(div().id("rp-card").flex_1().min_w(px(0.0)).h_full().overflow_y_scroll().rounded(px(us * ui::theme::size::RADIUS_TOOLBAR))
                .bg(c.toolbar).p(px(us * 12.0)).border_1().border_color(if focus { c.primary } else { c.toolbar }).child(body))
            .child(rail)
    }
}

/// The indent on the left of a paragraph in twips: the stated one, else the steps of the level
pub(crate) fn left_tw(p: &typeset::Paragraph) -> f32 {
    if p.left_twips != 0 {
        p.left_twips as f32
    } else {
        p.indent as f32 * 420.0
    }
}

/// The first line indent in twips (negative for a hanging indent); a count in characters is
/// taken at the size of the paragraph's first run
pub(crate) fn first_line_tw(p: &typeset::Paragraph) -> f32 {
    if let Some(ch) = p.first_line_chars {
        let pt = p.runs.first().and_then(|r| r.size_pt).unwrap_or(10.5);
        return ch / 100.0 * pt * 20.0;
    }
    p.first_line_twips as f32
}

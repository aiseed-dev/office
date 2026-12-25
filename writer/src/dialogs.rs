//! The dialogs that Euro-Office opens from "Show advanced settings" and from its context menus:
//! the paragraph's advanced settings (ParagraphSettingsAdvanced.js), the hyperlink dialog
//! (HyperlinkSettingsDialog.js), the table's and the image's advanced settings. One frame holds
//! them: a title, the list of tabs at the left, the body, and OK / Cancel at the foot, as the
//! window of Euro-Office is drawn.
//!
//! The values a dialog edits live in [`Dlg`] under ids that start with `d-` (numbers, check
//! boxes and the index of a drop-down) and `s-` (texts). The controls are the ones of the right
//! panel (`rpanel.rs`), which dispatch these ids to the functions here. OK writes the values to
//! the document in one step of undo; Cancel drops them.

use crate::rpanel::Look;
use crate::*;
use std::collections::HashMap;

const CM_PT: f32 = 72.0 / 2.54;
const CM_TW: f32 = 1440.0 / 2.54;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DlgKind {
    ParaAdv,
    Hyperlink,
    TableAdv,
    ImageAdv,
    Colour,
    PageSize,
    PageMargins,
    SplitCells,
    /// The columns of the section at the caret (CustomColumnsDialog.js)
    Columns,
    /// The line numbering of the section at the caret (LineNumbersDialog.js)
    LineNumbers,
    /// Create a new format (a copy of the one in use)
    NewFormat,
    /// Save as template
    SaveTemplate,
}

/// A dialog that is open and the values it holds
#[derive(Clone, Debug)]
pub(crate) struct Dlg {
    pub kind: DlgKind,
    pub tab: usize,
    pub n: HashMap<&'static str, f32>,
    pub s: HashMap<&'static str, String>,
    pub col: HashMap<&'static str, Option<u32>>,
    /// The tab stops of the paragraph: position (cm), alignment (0 left, 1 centre, 2 right,
    /// 3 decimal) and leader (0 none, 1 dots, 2 dashes, 3 underscore)
    pub tabs: Vec<(f32, u8, u8)>,
    pub tab_sel: Option<usize>,
    /// The list or panel button a colour window was opened from
    pub colour_target: Option<&'static str>,
    /// The letters the hyperlink dialog works on
    pub span: Option<std::ops::Range<usize>>,
    /// The values as the dialog showed them when it opened: OK writes only what was changed
    pub was: Option<Box<Dlg>>,
}

impl Dlg {
    pub(crate) fn new(kind: DlgKind) -> Self {
        Dlg { kind, tab: 0, n: HashMap::new(), s: HashMap::new(), col: HashMap::new(), tabs: Vec::new(), tab_sel: None, colour_target: None, span: None, was: None }
    }

    pub(crate) fn for_colour(target: &'static str) -> Self {
        let mut d = Dlg::new(DlgKind::Colour);
        d.colour_target = Some(target);
        d
    }

    /// Whether a value is another one than the dialog showed when it opened
    pub(crate) fn changed(&self, id: &str) -> bool {
        self.was.as_ref().is_none_or(|w| {
            let (a, b) = (self.n.get(id), w.n.get(id));
            a.zip(b).map_or(a != b, |(a, b)| (a - b).abs() > 1e-4) || self.s.get(id) != w.s.get(id) || self.col.get(id) != w.col.get(id)
        })
    }

    /// Keeps the values the dialog opens with, for [`Self::changed`]
    fn opened(mut self) -> Self {
        self.was = Some(Box::new(self.clone()));
        self
    }
}

/// The border widths of the drop-down (pt)
const BORDER_W: [f32; 8] = [0.0, 0.5, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];
const LEADERS: [Option<char>; 4] = [None, Some('.'), Some('-'), Some('_')];

impl Writer {
    // ---- values --------------------------------------------------------------------------

    pub(crate) fn dn(&self, id: &str) -> f32 {
        self.dlg.as_ref().and_then(|d| d.n.get(id).copied()).unwrap_or(0.0)
    }

    pub(crate) fn dset(&mut self, id: &'static str, v: f32) {
        if let Some(d) = self.dlg.as_mut() {
            d.n.insert(id, v);
        }
    }

    /// The range (step, least, greatest) of a number of the dialogs, in the unit shown
    pub(crate) fn dlg_range(id: &str) -> (f32, f32, f32) {
        match id {
            "d-ls" => (0.01, 0.0, 9.0),
            "d-il" | "d-ir" => (0.1, -55.87, 55.87),
            "d-cs" => (0.1, -5.0, 5.0),
            "d-tabpos" | "d-tabdef" => (0.1, 0.0, 55.87),
            "d-w" | "d-h" => (0.1, 0.1, 55.87),
            "d-pct" => (1.0, 0.0, 100.0),
            "d-mt" | "d-mb" | "d-ml" | "d-mr" => (0.01, 0.0, 5.0),
            // Page size and margins, in cm (PageSizeDialog.js and PageMarginsDialog.js)
            "d-pw" | "d-ph" => (0.1, 0.0, 118.9),
            "d-gt" | "d-gb" | "d-gl" | "d-gr" => (0.1, 0.0, 55.88),
            // Columns and rows of the split cell window (InsertTableDialog.js)
            "d-sc" => (1.0, 1.0, 63.0),
            "d-sr" => (1.0, 1.0, 100.0),
            // The number of columns of the columns window; their widths and spaces are in cm
            "d-cn" => (1.0, 1.0, 8.0),
            // The line numbering window: the first number, the distance and the step
            "d-lns" => (1.0, 1.0, 32767.0),
            "d-lnd" => (0.1, 0.0, 55.87),
            "d-lnc" => (1.0, 1.0, 100.0),
            _ => (0.1, 0.0, 55.87),
        }
    }

    pub(crate) fn dlg_num(&self, id: &str) -> f32 {
        self.dn(id)
    }

    /// The text a number field of a dialog shows
    pub(crate) fn dlg_text(&self, id: &str) -> String {
        let v = self.dn(id);
        let plain = id == "d-pct" || (id == "d-ls" && self.dn("d-lt") < 0.5);
        let unit = match id {
            "d-cs" => ui::t!("rp_pt"),
            "d-pct" => "%",
            _ => ui::t!("rp_cm"),
        };
        if id == "d-lnd" && v <= 0.0 {
            return ui::t!("ln_auto").to_string();
        }
        if id == "d-ls" && plain || id == "d-sc" || id == "d-sr" || id == "d-cn" || id == "d-lns" || id == "d-lnc" {
            return crate::rpanel::num_text(v);
        }
        format!("{} {}", crate::rpanel::num_text(v), unit)
    }

    pub(crate) fn dlg_set(&mut self, id: &'static str, v: f32) {
        let (_, mut lo, mut hi) = Self::dlg_range(id);
        // The page is at least as big as its margins and the margins fit on the page, as the
        // spin boxes of Euro-Office's two dialogs limit each other
        match id {
            "d-pw" => lo = lo.max(self.dn("d-minw")),
            "d-ph" => lo = lo.max(self.dn("d-minh")),
            "d-gt" | "d-gb" => hi = hi.min((self.dn("d-gh") - 0.26).max(0.0)),
            "d-gl" | "d-gr" => hi = hi.min((self.dn("d-gw") - 1.27).max(0.0)),
            _ => {}
        }
        // The split window counts whole columns and rows, up to what the cell can take
        let v = if matches!(id, "d-sc" | "d-sr" | "d-cn" | "d-lns" | "d-lnc") { v.round() } else { v };
        if id == "d-sc" {
            hi = hi.min(self.cell_split_limits().0 as f32);
        } else if id == "d-sr" {
            hi = hi.min(self.cell_split_limits().1 as f32);
        }
        self.dset(id, v.clamp(lo, hi.max(lo)));
        if id.starts_with("d-c") && id != "d-ctotal" {
            self.cols_dlg_edit(id);
        }
        // A typed size is no preset any more
        if matches!(id, "d-pw" | "d-ph") {
            self.dset("d-ppre", 255.0);
        }
    }

    pub(crate) fn dlg_checked(&self, id: &str) -> bool {
        if let Some(k) = id.strip_prefix("d-dir-") {
            return self.dn("d-dir") as u8 == k.parse::<u8>().unwrap_or(0);
        }
        if let Some(k) = id.strip_prefix("d-hlk-") {
            return self.dn("d-hlk") as u8 == k.parse::<u8>().unwrap_or(0);
        }
        self.dn(id) > 0.5
    }

    pub(crate) fn dlg_toggle(&mut self, id: &'static str) {
        if let Some(k) = id.strip_prefix("d-dir-") {
            self.dset("d-dir", k.parse::<u8>().unwrap_or(0) as f32);
        } else if let Some(k) = id.strip_prefix("d-hlk-") {
            self.dset("d-hlk", k.parse::<u8>().unwrap_or(0) as f32);
        } else {
            let on = self.dn(id) > 0.5;
            self.dset(id, if on { 0.0 } else { 1.0 });
            if id.starts_with("d-c") {
                self.cols_dlg_edit(id);
            }
        }
    }

    pub(crate) fn dlg_items(id: &str) -> Vec<(u8, &'static str)> {
        match id {
            "d-align" => vec![(0, ui::t!("left")), (1, ui::t!("centre")), (2, ui::t!("right")), (3, ui::t!("justify"))],
            "d-lt" => vec![(0, ui::t!("rp_multiple")), (1, ui::t!("rp_at_least")), (2, ui::t!("rp_exactly"))],
            "d-sp" => vec![(0, ui::t!("rp_none_paren")), (1, ui::t!("rp_first_line")), (2, ui::t!("rp_hanging"))],
            "d-bw" => vec![(0, ui::t!("rp_no_border")), (1, "0.5 pt"), (2, "1 pt"), (3, "1.5 pt"), (4, "2.25 pt"), (5, "3 pt"), (6, "4.5 pt"), (7, "6 pt")],
            "d-tabal" => vec![(0, ui::t!("left")), (1, ui::t!("centre")), (2, ui::t!("right")), (3, ui::t!("rp_decimal"))],
            "d-tablead" => vec![(0, ui::t!("rp_none")), (1, "....."), (2, "-----"), (3, "_____")],
            "d-tbalign" => vec![(0, ui::t!("left")), (1, ui::t!("centre")), (2, ui::t!("right"))],
            // The presets of the page size dialog end with "Custom" (255)
            "d-ppre" => ui::papers::SIZES
                .iter()
                .enumerate()
                .map(|(i, (n, _, _))| (i as u8, ui::papers::display(n)))
                .chain([(255, ui::t!("pp_custom"))])
                .collect(),
            "d-gor" => vec![(0, ui::t!("pp_portrait")), (1, ui::t!("pp_landscape"))],
            // Line numbering: when the numbers start again, and which sections the window changes
            "d-lnr" => vec![(0, ui::t!("ln_restart_page")), (1, ui::t!("ln_restart_section")), (2, ui::t!("ln_continuous"))],
            "d-lna" => vec![(0, ui::t!("ln_section")), (1, ui::t!("ln_forward")), (2, ui::t!("ln_document"))],
            _ => Vec::new(),
        }
    }

    pub(crate) fn dlg_item(&self, id: &str) -> u8 {
        let key: &str = match id {
            "d-bw" => "d-bw",
            other => other,
        };
        self.dn(key) as u8
    }

    pub(crate) fn dlg_pick(&mut self, id: &'static str, item: u8) {
        self.dset(id, item as f32);
        if id == "d-ppre" {
            // A preset fills the width and height the way the page is turned; one that is
            // smaller than the margins allow leaves the choice at "Custom"
            if let Some((_, w, h)) = ui::papers::SIZES.get(item as usize) {
                let (w, h) = if self.dn("d-port") > 0.5 { (*w, *h) } else { (*h, *w) };
                let (w, h) = (w / 10.0, h / 10.0);
                if w < self.dn("d-minw") || h < self.dn("d-minh") {
                    self.dset("d-ppre", 255.0);
                }
                self.dset("d-pw", w);
                self.dset("d-ph", h);
            }
        }
        if id == "d-gor" {
            // Turning the page turns the margins with it (PageMarginsDialog.js)
            if (item == 1) != (self.dn("d-gw") > self.dn("d-gh")) {
                let (t, b, l, r) = (self.dn("d-gt"), self.dn("d-gb"), self.dn("d-gl"), self.dn("d-gr"));
                let to_landscape = item == 1;
                let (nt, nb, nl, nr) = if to_landscape { (l, r, b, t) } else { (r, l, t, b) };
                let (w, h) = (self.dn("d-gw"), self.dn("d-gh"));
                self.dset("d-gw", h);
                self.dset("d-gh", w);
                for (k, v) in [("d-gt", nt), ("d-gb", nb), ("d-gl", nl), ("d-gr", nr)] {
                    self.dset(k, v);
                }
            }
        }
        // Euro-Office starts the other line rules and a first line indent from a usual value
        if id == "d-lt" && item > 0 && self.dn("d-ls") < 0.5 {
            self.dset("d-ls", 0.5);
        }
        if id == "d-lt" && item == 0 && self.dn("d-ls") < 0.1 {
            self.dset("d-ls", 1.0);
        }
        if id == "d-sp" && item > 0 && self.dn("d-isp") < 0.01 {
            self.dset("d-isp", 1.25);
        }
    }

    pub(crate) fn dlg_colour(&self, id: &str) -> Option<u32> {
        self.dlg.as_ref().and_then(|d| d.col.get(id).copied().flatten())
    }

    pub(crate) fn dlg_set_colour(&mut self, id: &'static str, c: Option<u32>) {
        if let Some(d) = self.dlg.as_mut() {
            d.col.insert(id, c);
        }
    }

    pub(crate) fn dlg_text_value(&self, id: &str) -> String {
        if let Some(t) = self.colour_channel_text(id) {
            return t;
        }
        self.dlg.as_ref().and_then(|d| d.s.get(id).cloned()).unwrap_or_default()
    }

    pub(crate) fn dlg_set_text(&mut self, id: &'static str, t: String) {
        if let Some(d) = self.dlg.as_mut() {
            d.s.insert(id, t);
        }
    }

    // ---- opening -------------------------------------------------------------------------

    pub(crate) fn dlg_close(&mut self) {
        self.rp_field = None;
        self.rp_combo = None;
        self.dlg = None;
        self.dlg_pos = None;
        self.dlg_grab = None;
    }

    /// The paragraph's advanced settings: the values of the paragraph at the cursor
    pub(crate) fn dlg_open_para(&mut self) {
        let Some(p) = self.rp_para() else { return };
        let mut d = Dlg::new(DlgKind::ParaAdv);
        let cm = |tw: f32| tw / CM_TW;
        d.n.insert("d-align", match p.align {
            Align::Center => 1.0,
            Align::Right => 2.0,
            Align::Justify | Align::Distribute => 3.0,
            _ => 0.0,
        });
        // The values in effect (own, style, document default), as Euro-Office's dialog shows
        let (left, right, eff_first) = self.rp_indent_eff(&p);
        d.n.insert("d-il", cm(left));
        d.n.insert("d-ir", cm(right));
        let fl = if let Some(ch) = p.first_line_chars {
            ch / 100.0 * p.runs.first().and_then(|r| r.size_pt).unwrap_or(10.5) * 20.0
        } else {
            eff_first
        };
        d.n.insert("d-sp", if fl > 0.5 { 1.0 } else if fl < -0.5 { 2.0 } else { 0.0 });
        d.n.insert("d-isp", cm(fl.abs()));
        let (sb, sa) = self.rp_space_eff(&p);
        d.n.insert("d-sb", sb / CM_PT);
        d.n.insert("d-sa", sa / CM_PT);
        match self.rp_line_eff(&p) {
            (Some((pt, exact)), _) => {
                d.n.insert("d-lt", if exact { 2.0 } else { 1.0 });
                d.n.insert("d-ls", pt / CM_PT);
            }
            (None, mult) => {
                d.n.insert("d-lt", 0.0);
                d.n.insert("d-ls", mult);
            }
        }
        d.n.insert("d-same", (p.contextual_spacing == Some(true)) as u8 as f32);
        d.n.insert("d-dir", (p.flags.bidi == Some(true)) as u8 as f32);
        d.n.insert("d-pbb", p.page_break_before as u8 as f32);
        d.n.insert("d-widow", (p.widow_control != Some(false)) as u8 as f32);
        d.n.insert("d-keepnext", (p.keep_next == Some(true)) as u8 as f32);
        d.n.insert("d-keeplines", (p.keep_lines == Some(true)) as u8 as f32);
        let b = p.border;
        d.n.insert("d-bt", b.top as u8 as f32);
        d.n.insert("d-bb", b.bottom as u8 as f32);
        d.n.insert("d-bl", b.left as u8 as f32);
        d.n.insert("d-br", b.right as u8 as f32);
        let w = if b.top || b.bottom || b.left || b.right { if b.w_pt > 0.0 { b.w_pt } else { 0.5 } } else { 1.0 };
        let wi = BORDER_W.iter().position(|v| (*v - w).abs() < 0.01).unwrap_or(1);
        d.n.insert("d-bw", wi as f32);
        d.col.insert("d-fill", p.shade.as_deref().and_then(|h| u32::from_str_radix(h, 16).ok()));
        let f = p.runs.first().map(|r| r.fmt.clone()).unwrap_or_default();
        d.n.insert("d-strike", f.strike as u8 as f32);
        d.n.insert("d-sup", f.superscript as u8 as f32);
        d.n.insert("d-sub", f.subscript as u8 as f32);
        d.n.insert("d-caps", f.caps as u8 as f32);
        d.n.insert("d-cs", f.spacing_pt);
        d.n.insert("d-tabdef", self.doc.kinsoku_rules.tab_step() as f32 / CM_TW);
        d.n.insert("d-tabpos", 1.25);
        d.tabs = p
            .tab_stops
            .iter()
            .map(|t| {
                (
                    t.twips as f32 / CM_TW,
                    match t.kind {
                        typeset::TabKind::Left => 0,
                        typeset::TabKind::Center => 1,
                        typeset::TabKind::Right => 2,
                        typeset::TabKind::Decimal => 3,
                    },
                    LEADERS.iter().position(|l| *l == t.leader).unwrap_or(0) as u8,
                )
            })
            .collect();
        self.rp_field = None;
        self.rp_combo = None;
        self.menu_at = None;
        self.dlg_pos = None;
        self.dlg = Some(d.opened());
    }

    /// The hyperlink dialog: the link of the selection, or a new one
    pub(crate) fn dlg_open_link(&mut self) {
        let mut d = Dlg::new(DlgKind::Hyperlink);
        // The caret or the selection in a link: the whole link is what is edited (Euro-Office)
        let (sel, f) = self.link_range_here().unwrap_or_else(|| (self.scope_ed().selection(), Default::default()));
        let shown = self.scope_ed().text().get(sel.clone()).unwrap_or("").to_string();
        d.span = Some(sel);
        d.s.insert("s-url", f.link.clone().unwrap_or_default());
        d.s.insert("s-disp", shown);
        d.s.insert("s-tip", f.link_attrs.as_ref().and_then(|a| a.tooltip.clone()).unwrap_or_default());
        d.s.insert("s-anchor", f.link_attrs.as_ref().and_then(|a| a.anchor.clone()).unwrap_or_default());
        d.n.insert("d-hlk", (f.link.is_none() && f.link_attrs.as_ref().is_some_and(|a| a.anchor.is_some())) as u8 as f32);
        self.rp_field = None;
        self.rp_combo = None;
        self.menu_at = None;
        self.dlg_pos = None;
        self.dlg = Some(d);
        // As Euro-Office: the address box has the focus when the window opens
        self.rp_begin("s-url");
    }

    /// The table's advanced settings
    pub(crate) fn dlg_open_table(&mut self) {
        let Some((t, _, _)) = self.rp_table_pub() else { return };
        let mut d = Dlg::new(DlgKind::TableAdv);
        let total: f32 = t.col_mm.iter().sum();
        d.n.insert("d-w", (t.width_mm.unwrap_or(total)) / 10.0);
        d.n.insert("d-pct", t.width_pct.unwrap_or(0.0));
        d.n.insert("d-usepct", t.width_pct.is_some() as u8 as f32);
        d.n.insert("d-tbalign", match t.align {
            Some(Align::Center) => 1.0,
            Some(Align::Right) => 2.0,
            _ => 0.0,
        });
        d.n.insert("d-tbind", t.indent_mm / 10.0);
        let m = t.cell_mar_mm.unwrap_or([0.0, 1.9, 0.0, 1.9]);
        d.n.insert("d-mt", m[0] / 10.0);
        d.n.insert("d-mr", m[1] / 10.0);
        d.n.insert("d-mb", m[2] / 10.0);
        d.n.insert("d-ml", m[3] / 10.0);
        d.n.insert("d-autofit", (!t.fixed_layout) as u8 as f32);
        d.s.insert("s-alttitle", t.alt_title.clone().unwrap_or_default());
        d.s.insert("s-altdesc", t.alt_descr.clone().unwrap_or_default());
        self.rp_field = None;
        self.rp_combo = None;
        self.menu_at = None;
        self.dlg_pos = None;
        self.dlg = Some(d.opened());
    }

    /// The advanced settings of the picked picture or shape: its size
    pub(crate) fn dlg_open_image(&mut self) {
        let Some(b) = self.selection_box() else { return };
        let mut d = Dlg::new(DlgKind::ImageAdv);
        d.n.insert("d-w", b.w_mm / 10.0);
        d.n.insert("d-h", b.h_mm / 10.0);
        d.n.insert("d-keep", 1.0);
        d.n.insert("d-ratio", if b.h_mm > 0.0 { b.w_mm / b.h_mm } else { 1.0 });
        self.rp_field = None;
        self.rp_combo = None;
        self.menu_at = None;
        self.dlg_pos = None;
        self.dlg = Some(d.opened());
    }

    /// The page setup of the section the caret is in
    pub(crate) fn page_at_caret(&self) -> typeset::PageSetup {
        let (pi, _) = self.cursor_para();
        if let Some(k) = self.section_end_block(pi) {
            if let typeset::Block::Para(p) = &self.doc.blocks[k] {
                if let Some(sb) = p.sect.as_ref() {
                    return sb.page;
                }
            }
        }
        self.pg
    }

    pub(crate) fn dlg_show(&mut self, d: Dlg) {
        self.rp_field = None;
        self.rp_combo = None;
        self.menu_at = None;
        self.open_list = None;
        self.dlg_pos = None;
        self.dlg = Some(d);
    }

    /// "Custom page size": the preset, the width and the height of the section at the caret
    pub(crate) fn dlg_open_pagesize(&mut self) {
        let pg = self.page_at_caret();
        let mut d = Dlg::new(DlgKind::PageSize);
        let portrait = pg.w_mm < pg.h_mm;
        d.n.insert("d-pw", pg.w_mm / 10.0);
        d.n.insert("d-ph", pg.h_mm / 10.0);
        d.n.insert("d-port", portrait as u8 as f32);
        d.n.insert("d-minw", (pg.left_mm + pg.right_mm + 12.7) / 10.0);
        d.n.insert("d-minh", (pg.top_mm + pg.bottom_mm + 2.6) / 10.0);
        let (a, b) = if portrait { (pg.w_mm, pg.h_mm) } else { (pg.h_mm, pg.w_mm) };
        let pre = ui::papers::SIZES.iter().position(|(_, w, h)| (w - a).abs() < 0.1 && (h - b).abs() < 0.1);
        d.n.insert("d-ppre", pre.map_or(255.0, |i| i as f32));
        self.dlg_show(d);
    }

    /// "Custom margins": the four margins and the orientation of the section at the caret
    pub(crate) fn dlg_open_margins(&mut self) {
        let pg = self.page_at_caret();
        let mut d = Dlg::new(DlgKind::PageMargins);
        d.n.insert("d-gt", pg.top_mm / 10.0);
        d.n.insert("d-gb", pg.bottom_mm / 10.0);
        d.n.insert("d-gl", pg.left_mm / 10.0);
        d.n.insert("d-gr", pg.right_mm / 10.0);
        d.n.insert("d-gw", pg.w_mm / 10.0);
        d.n.insert("d-gh", pg.h_mm / 10.0);
        d.n.insert("d-gor", (pg.w_mm > pg.h_mm) as u8 as f32);
        d.n.insert("d-gor0", (pg.w_mm > pg.h_mm) as u8 as f32);
        self.dlg_show(d);
    }

    /// "Split cell": the number of columns and rows the cell at the caret is split into
    pub(crate) fn dlg_open_split(&mut self) {
        if !self.cell_can_split() {
            return;
        }
        let (mc, mr) = self.cell_split_limits();
        let mut d = Dlg::new(DlgKind::SplitCells);
        d.n.insert("d-sc", 2.0f32.min(mc as f32));
        d.n.insert("d-sr", 2.0f32.min(mr as f32));
        self.dlg_show(d);
    }

    // ---- OK ------------------------------------------------------------------------------

    /// An event of the user: one step of undo of its own (the flag that says "this step took its
    /// checkpoint" is down before and after it, as `run_cmd` does)
    pub(crate) fn dlg_ok(&mut self) {
        self.acted = false;
        self.dlg_ok_inner();
        self.acted = false;
    }

    fn dlg_ok_inner(&mut self) {
        self.rp_commit();
        // A name that is empty or taken keeps the window open (Enter must not skip the check
        // that greys OK)
        if self.dlg.as_ref().is_some_and(|d| matches!(d.kind, DlgKind::NewFormat | DlgKind::SaveTemplate)) && !self.dlg_can_ok() {
            return;
        }
        let Some(d) = self.dlg.take() else { return };
        self.rp_combo = None;
        match d.kind {
            DlgKind::ParaAdv => self.dlg_apply_para(&d),
            DlgKind::Hyperlink => self.dlg_apply_link(&d),
            DlgKind::TableAdv => self.dlg_apply_table(&d),
            DlgKind::ImageAdv => self.dlg_apply_image(&d),
            DlgKind::Colour => self.dlg_apply_colour(&d),
            DlgKind::PageSize => {
                let (w, h) = (r2(d.n["d-pw"] * 10.0), r2(d.n["d-ph"] * 10.0));
                self.set_page(move |pg| {
                    pg.w_mm = w;
                    pg.h_mm = h;
                });
            }
            DlgKind::SplitCells => self.cell_split_to(d.n["d-sc"] as usize, d.n["d-sr"] as usize),
            DlgKind::Columns => self.cols_dlg_apply(&d),
            DlgKind::LineNumbers => self.ln_dlg_apply(&d),
            DlgKind::NewFormat => self.fmt_new_apply(d.s.get("s-fname").map(String::as_str).unwrap_or("")),
            DlgKind::SaveTemplate => self.tpl_save_apply(
                d.s.get("s-tname").map(String::as_str).unwrap_or(""),
                d.n.get("d-tplace").copied().unwrap_or(0.0) > 0.5,
            ),
            DlgKind::PageMargins => {
                let m = |k: &str| r2(d.n[k] * 10.0);
                let (top, bottom, left, right) = (m("d-gt"), m("d-gb"), m("d-gl"), m("d-gr"));
                let turned = d.n["d-gor"] != d.n["d-gor0"];
                let (w, h) = (m("d-gw"), m("d-gh"));
                self.set_page(move |pg| {
                    pg.top_mm = top;
                    pg.bottom_mm = bottom;
                    pg.left_mm = left;
                    pg.right_mm = right;
                    if turned {
                        pg.w_mm = w;
                        pg.h_mm = h;
                    }
                });
                self.last_margins = Some([top, left, bottom, right]);
                // Euro-Office keeps "Last Custom" between runs
                if !cfg!(test) {
                    ui::settings::set("last_margins", &format!("{top},{left},{bottom},{right}"));
                }
            }
        }
    }

    fn dlg_apply_para(&mut self, d: &Dlg) {
        let n = |k: &str| d.n.get(k).copied().unwrap_or(0.0);
        let align = match n("d-align") as u8 {
            1 => Align::Center,
            2 => Align::Right,
            3 => Align::Justify,
            _ => Align::Left,
        };
        let (il, ir) = ((n("d-il") * CM_TW).round() as i32, (n("d-ir") * CM_TW).round() as i32);
        let sp = n("d-sp") as u8;
        let isp = (n("d-isp") * CM_TW).round() as i32;
        let (sb, sa) = (n("d-sb") * CM_PT, n("d-sa") * CM_PT);
        let lt = n("d-lt") as u8;
        let ls = n("d-ls");
        let same = n("d-same") > 0.5;
        let rtl = n("d-dir") > 0.5;
        let (pbb, widow, keepnext, keeplines) = (n("d-pbb") > 0.5, n("d-widow") > 0.5, n("d-keepnext") > 0.5, n("d-keeplines") > 0.5);
        let sides = (n("d-bt") > 0.5, n("d-bb") > 0.5, n("d-bl") > 0.5, n("d-br") > 0.5);
        let bw = BORDER_W.get(n("d-bw") as usize).copied().unwrap_or(0.5);
        let fill = d.col.get("d-fill").copied().flatten();
        let (strike, sup, sub, caps, cs) = (n("d-strike") > 0.5, n("d-sup") > 0.5, n("d-sub") > 0.5, n("d-caps") > 0.5, n("d-cs"));
        let tabs: Vec<typeset::TabStop> = d
            .tabs
            .iter()
            .map(|(pos, al, lead)| typeset::TabStop {
                twips: (pos * CM_TW).round() as i32,
                kind: match al {
                    1 => typeset::TabKind::Center,
                    2 => typeset::TabKind::Right,
                    3 => typeset::TabKind::Decimal,
                    _ => typeset::TabKind::Left,
                },
                leader: LEADERS.get(*lead as usize).copied().flatten(),
            })
            .collect();
        let was_tabs = d.was.as_ref().map(|w| w.tabs.clone());
        let ch = |ids: &[&str]| ids.iter().any(|id| d.changed(id));
        let (c_align, c_il, c_ir) = (ch(&["d-align"]), ch(&["d-il"]), ch(&["d-ir"]));
        let (c_first, c_sb, c_sa, c_line) = (ch(&["d-sp", "d-isp"]), ch(&["d-sb"]), ch(&["d-sa"]), ch(&["d-lt", "d-ls"]));
        let (c_same, c_dir, c_pbb, c_widow) = (ch(&["d-same"]), ch(&["d-dir"]), ch(&["d-pbb"]), ch(&["d-widow"]));
        let (c_next, c_lines, c_fill) = (ch(&["d-keepnext"]), ch(&["d-keeplines"]), ch(&["d-fill"]));
        // The width of a line that is not there is not a change of the paragraph
        let c_border = ch(&["d-bt", "d-bb", "d-bl", "d-br"]) || (ch(&["d-bw"]) && (sides.0 || sides.1 || sides.2 || sides.3));
        let c_tabs = was_tabs.is_none_or(|w| w != d.tabs);
        let (c_strike, c_pos, c_caps, c_cs) = (ch(&["d-strike"]), ch(&["d-sup", "d-sub"]), ch(&["d-caps"]), ch(&["d-cs"]));
        // OK with nothing changed is not a change of the document
        if ![c_align, c_il, c_ir, c_first, c_sb, c_sa, c_line, c_same, c_dir, c_pbb, c_widow, c_next, c_lines, c_fill, c_border, c_tabs, c_strike, c_pos, c_caps, c_cs].contains(&true) {
            return;
        }
        self.para(move |p| {
            if c_align {
                p.align = align;
                p.align_itta = true;
            }
            if c_il {
                p.left_twips = il;
                p.state_indent(&[0]);
                if p.list == ListKind::None {
                    p.indent = 0;
                }
            }
            if c_ir {
                p.right_twips = ir;
                p.state_indent(&[1]);
            }
            if c_first {
                p.first_line_chars = None;
                p.first_line_twips = match sp {
                    1 => isp,
                    2 => -isp,
                    _ => 0,
                };
                p.state_indent(&[2]);
            }
            if c_sb {
                p.space_before_pt = sb;
                p.before_itta = true;
                p.auto_before = Some(false);
            }
            if c_sa {
                p.space_after_pt = sa;
                p.after_itta = true;
                p.auto_after = Some(false);
            }
            if c_line {
                if lt == 0 {
                    p.line_pt = None;
                    p.line_spacing = ls.max(0.1);
                    p.line_itta = true;
                } else {
                    p.line_pt = Some(((ls * CM_PT).max(1.0), lt == 2));
                }
            }
            if c_same {
                p.contextual_spacing = Some(same);
            }
            if c_dir {
                p.flags.bidi = Some(rtl);
            }
            if c_pbb {
                p.page_break_before = pbb;
            }
            if c_widow {
                p.widow_control = Some(widow);
            }
            if c_next {
                p.keep_next = Some(keepnext);
            }
            if c_lines {
                p.keep_lines = Some(keeplines);
            }
            if c_border {
                let any = sides.0 || sides.1 || sides.2 || sides.3;
                p.border = typeset::ParaBorder {
                    top: sides.0,
                    bottom: sides.1,
                    left: sides.2,
                    right: sides.3,
                    w_pt: if bw > 0.0 { bw } else { 0.5 },
                    pens: Default::default(),
                    ..if any { p.border } else { Default::default() }
                };
                p.boxed = sides.0 && sides.1 && sides.2 && sides.3;
                p.border_itta = true;
            }
            if c_fill {
                p.shade = fill.map(|v| format!("{v:06X}"));
            }
            if c_tabs {
                p.tab_stops = tabs.clone();
                p.tabs_itta = true;
            }
            for r in &mut p.runs {
                if c_strike {
                    r.fmt.strike = strike;
                }
                if c_pos {
                    r.fmt.superscript = sup;
                    r.fmt.subscript = sub && !sup;
                }
                if c_caps {
                    r.fmt.caps = caps;
                }
                if c_cs {
                    r.fmt.spacing_pt = cs;
                }
            }
        });
        self.status = ui::t!("rp_para_settings_set").into();
    }

    fn dlg_apply_link(&mut self, d: &Dlg) {
        let s = |k: &str| d.s.get(k).cloned().unwrap_or_default();
        let internal = d.n.get("d-hlk").copied().unwrap_or(0.0) > 0.5;
        let (url, anchor, tip, disp) = (s("s-url").trim().to_string(), s("s-anchor"), s("s-tip"), s("s-disp"));
        if (!internal && url.is_empty()) || (internal && anchor.is_empty()) {
            return;
        }
        if self.protected() || self.refuse_external_table() {
            return;
        }
        let Some(span) = d.span.clone().filter(|r| self.scope_ed().text().get(r.clone()).is_some()) else { return };
        self.checkpoint(false);
        let was = self.scope_ed().text()[span.clone()].to_string();
        // The text of the link takes the place of what it is made of, when it was changed
        let text = if !disp.is_empty() { disp } else if !was.is_empty() { was.clone() } else if internal { anchor.clone() } else { url.clone() };
        let range = if text == was {
            span
        } else {
            let hf = self.hf_edit.is_some();
            let ed = if hf { &mut self.hf_ed } else { &mut self.ed };
            ed.move_to(span.start, false);
            ed.move_to(span.end, true);
            ed.insert(&text);
            if hf {
                self.on_edited();
            } else {
                self.flush_target();
            }
            span.start..span.start + text.len()
        };
        let link = (!internal).then_some(url);
        let anchor = internal.then_some(anchor);
        let tip = (!tip.is_empty()).then_some(tip);
        self.fmt_apply_range(range, &move |r| {
            let f = &mut r.fmt;
            let new = f.link.is_none() && f.link_attrs.as_ref().is_none_or(|a| a.anchor.is_none());
            let mut a = f.link_attrs.take().map(|a| *a).unwrap_or_default();
            a.anchor = anchor.clone();
            a.tooltip = tip.clone();
            f.link = link.clone();
            f.link_attrs = (!a.is_empty()).then(|| Box::new(a));
            if new {
                // The look Euro-Office gives a link: blue and underlined
                f.underline = true;
                f.color = Some("0563C1".into());
            }
        });
        self.status = ui::t!("rp_link_set").into();
    }

    fn dlg_apply_table(&mut self, d: &Dlg) {
        let n = |k: &str| d.n.get(k).copied().unwrap_or(0.0);
        let s = |k: &str| d.s.get(k).cloned().unwrap_or_default();
        let (usepct, pct, w) = (n("d-usepct") > 0.5, n("d-pct"), n("d-w") * 10.0);
        let align = match n("d-tbalign") as u8 {
            1 => Some(Align::Center),
            2 => Some(Align::Right),
            _ => None,
        };
        let ind = n("d-tbind") * 10.0;
        let mar = [n("d-mt") * 10.0, n("d-mr") * 10.0, n("d-mb") * 10.0, n("d-ml") * 10.0];
        let autofit = n("d-autofit") > 0.5;
        let (title, descr) = (s("s-alttitle"), s("s-altdesc"));
        let ch = |ids: &[&str]| ids.iter().any(|id| d.changed(id));
        let (c_w, c_align, c_ind) = (ch(&["d-usepct"]) || ch(&[if usepct { "d-pct" } else { "d-w" }]), ch(&["d-tbalign"]), ch(&["d-tbind"]));
        let (c_mar, c_fit) = (ch(&["d-mt", "d-mr", "d-mb", "d-ml"]), ch(&["d-autofit"]));
        let (c_title, c_descr) = (ch(&["s-alttitle"]), ch(&["s-altdesc"]));
        // OK with nothing changed is not a change of the document
        if ![c_w, c_align, c_ind, c_mar, c_fit, c_title, c_descr].contains(&true) {
            return;
        }
        self.table_edit_pub(move |t| {
            if c_w {
                t.width_pct = usepct.then_some(pct);
                if !usepct && w > 0.0 {
                    let total: f32 = t.col_mm.iter().sum();
                    if total > 0.0 && (total - w).abs() > 0.05 {
                        let k = w / total;
                        for c in &mut t.col_mm {
                            *c *= k;
                        }
                    }
                    t.width_mm = Some(w);
                }
            }
            if c_align {
                t.align = align;
            }
            if c_ind {
                t.indent_mm = ind;
            }
            if c_mar {
                t.cell_mar_mm = Some(mar);
            }
            if c_fit {
                t.fixed_layout = !autofit;
            }
            if c_title {
                t.alt_title = (!title.is_empty()).then(|| title.clone());
            }
            if c_descr {
                t.alt_descr = (!descr.is_empty()).then(|| descr.clone());
            }
        });
        self.status = ui::t!("rp_table_settings_set").into();
    }

    fn dlg_apply_image(&mut self, d: &Dlg) {
        let (w, h) = (d.n.get("d-w").copied().unwrap_or(0.0) * 10.0, d.n.get("d-h").copied().unwrap_or(0.0) * 10.0);
        if !d.changed("d-w") && !d.changed("d-h") {
            return;
        }
        self.drawing_checkpoint();
        self.rp_resize(Some(w), Some(h));
        self.status = ui::t!("rp_image_settings_set").into();
    }

    // ---- drawing -------------------------------------------------------------------------

    /// The window of a dialog: title, tabs at the left, body, OK and Cancel
    fn dlg_window(&self, cx: &mut Context<Self>, look: &Look, title: &str, w: f32, h: f32, tabs: &[&str], tab: usize, body: gpui::Div) -> gpui::Div {
        self.dlg_window_scroll(cx, look, title, w, h, tabs, tab, body, true)
    }

    /// The same; with `scroll` off the body does not clip, so a drop-down list can reach past the
    /// foot of the window (Euro-Office's lists are drawn over the window)
    #[allow(clippy::too_many_arguments)]
    fn dlg_window_scroll(&self, cx: &mut Context<Self>, look: &Look, title: &str, w: f32, h: f32, tabs: &[&str], tab: usize, body: gpui::Div, scroll: bool) -> gpui::Div {
        let c = look.c;
        let us = look.us;
        // The sizes given are the content boxes Euro-Office reports; its window adds the 1 px
        // frame on each side, measured 2 px more in both directions (round 21)
        let (w, h) = (w + 2.0, h + 2.0);
        let mut tab_list = div().flex_none().w(px(us * 161.0)).h_full().flex().flex_col().gap(px(us * 2.0)).px(px(us * 6.0)).py(px(us * 4.0))
            .border_r_1().border_color(c.divider);
        // The page that is open has a light tint of the main colour behind it, as in Euro-Office
        // `--highlight-category-button-pressed`: rgba(18, 132, 238, 0.12) in both themes
        let tint = {
            let (k, r, g, b) = (0.12, 18.0 / 255.0, 132.0 / 255.0, 238.0 / 255.0);
            gpui::Rgba { r: c.toolbar.r + (r - c.toolbar.r) * k, g: c.toolbar.g + (g - c.toolbar.g) * k, b: c.toolbar.b + (b - c.toolbar.b) * k, a: 1.0 }
        };
        for (i, t) in tabs.iter().enumerate() {
            let on = i == tab;
            tab_list = tab_list.child(div().id(SharedString::from(format!("dlg-tab-{i}"))).h(px(us * 37.0)).px(px(us * 10.0)).flex().items_center()
                .rounded(px(us * 4.0)).text_size(px(us * 12.0)).text_color(c.text).font_weight(gpui::FontWeight::BOLD)
                .bg(if on { tint } else { gpui::transparent_black().into() }).cursor_pointer().hover(move |s| s.bg(if on { tint } else { c.hover }))
                .child(SharedString::from(t.to_string()))
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.rp_commit();
                    t.rp_combo = None;
                    if let Some(d) = t.dlg.as_mut() {
                        d.tab = i;
                    }
                    cx.notify()
                })));
        }
        let main = div().flex().flex_row().flex_1().min_h(px(0.0)).child(if tabs.len() > 1 { tab_list } else { div() })
            .child({
                let b = div().id("dlg-body").flex_1().min_w(px(0.0)).h_full().px(px(us * if tabs.len() > 1 { 20.0 } else { 16.0 })).pt(px(us * 7.0)).pb(px(us * 12.0)).child(body);
                if scroll { b.overflow_y_scroll() } else { b }
            });
        // Only the windows with pages (Euro-Office's advanced settings) have a line above the buttons
        let footer = div().flex_none().h(px(us * 54.0)).flex().flex_row().items_center().justify_center().gap(px(us * 8.0))
            .when(tabs.len() > 1, |d| d.border_t_1().border_color(c.divider))
            .child(self.dlg_ok_button(cx, look))
            .child(div().id("dlg-cancel").w(px(us * 86.0)).h(px(us * 24.0)).flex().items_center().justify_center().rounded(px(us * 4.0))
                .border_1().border_color(c.control_border).text_color(c.text).text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD).cursor_pointer()
                .hover(move |s| s.bg(c.hover))
                .child(ui::t!("cancel"))
                .on_click(cx.listener(|t, _, _, cx| {
                    t.dlg_close();
                    cx.notify()
                })));
        let (dw, dh) = (us * w, us * h);
        let titlebar = div().id("dlg-title").flex_none().h(px(us * 33.0)).flex().flex_row().items_center().justify_center().relative()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, e: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let (vw, vh) = t.win_wh.get();
                let (x0, y0) = t.dlg_pos.unwrap_or(((vw - dw) / 2.0, (vh - dh) / 2.0));
                t.dlg_pos = Some((x0, y0));
                t.dlg_grab = Some((f32::from(e.position.x), f32::from(e.position.y), x0, y0, dw, dh));
                cx.notify();
            }))
            .child(div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(SharedString::from(title.to_string())))
            .child(div().id("dlg-x").absolute().right(px(us * 8.0)).top(px(us * 6.0)).w(px(us * 22.0)).h(px(us * 22.0)).flex().items_center().justify_center()
                .rounded(px(us * 3.0)).cursor_pointer().hover(move |s| s.bg(c.hover))
                .child(ui::glyph::glyph(ui::glyph::Glyph::CrossThin, us * 20.0, gpui::Rgba { r: c.icon.r * 0.7 + c.toolbar.r * 0.3, g: c.icon.g * 0.7 + c.toolbar.g * 0.3, b: c.icon.b * 0.7 + c.toolbar.b * 0.3, a: 1.0 }))
                .on_click(cx.listener(|t, _, _, cx| {
                    t.dlg_close();
                    cx.notify()
                })));
        div().w(px(us * w)).h(px(us * h)).flex().flex_col().rounded(px(us * 8.0)).bg(c.toolbar).border_1().border_color(c.border).shadow_lg()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(titlebar)
            .child(div().w_full().h(px(1.0)).bg(c.divider))
            .child(main)
            .child(footer)
    }

    /// A section title of a dialog: Euro-Office sets it 8 px lower than the row above and 5 px
    /// closer to its own controls than the plain row gap
    /// Whether OK can be pressed: a hyperlink needs its address (or a bookmark)
    pub(crate) fn dlg_can_ok(&self) -> bool {
        let Some(d) = self.dlg.as_ref() else { return true };
        match d.kind {
            DlgKind::Hyperlink => {
                let internal = d.n.get("d-hlk").copied().unwrap_or(0.0) > 0.5;
                let key = if internal { "s-anchor" } else { "s-url" };
                let typed = if self.rp_field == Some(key) { self.rp_ed.text().to_string() } else { d.s.get(key).cloned().unwrap_or_default() };
                !typed.trim().is_empty()
            }
            DlgKind::PageMargins => self.margins_error().is_none(),
            DlgKind::NewFormat => {
                let typed = self.dlg_typed("s-fname");
                !typed.trim().is_empty() && !self.fmt_name_taken(&typed)
            }
            DlgKind::SaveTemplate => !self.dlg_typed("s-tname").trim().is_empty(),
            _ => true,
        }
    }

    /// Why the margins cannot be applied, as Euro-Office words it
    pub(crate) fn margins_error(&self) -> Option<&'static str> {
        let n = |k| self.dn(k);
        if n("d-gl") + n("d-gr") > n("d-gw") - 1.27 + 0.001 {
            Some(ui::t!("pg_margins_err_w"))
        } else if n("d-gt") + n("d-gb") > n("d-gh") - 0.26 + 0.001 {
            Some(ui::t!("pg_margins_err_h"))
        } else {
            None
        }
    }

    /// The OK button of a dialog; it is dimmed and does nothing while [`Self::dlg_can_ok`] is false
    fn dlg_ok_button(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Stateful<gpui::Div> {
        let (c, us) = (look.c, look.us);
        let d = div().id("dlg-ok").w(px(us * 86.0)).h(px(us * 24.0)).flex().items_center().justify_center().rounded(px(us * 4.0))
            .bg(c.primary).text_color(gpui::white()).text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD)
            .child(ui::t!("ok"));
        if self.dlg_can_ok() {
            d.cursor_pointer().hover(move |s| s.bg(c.primary_hover)).on_click(cx.listener(|t, _, _, cx| {
                t.dlg_ok();
                cx.notify()
            }))
        } else {
            d.opacity(c.disabled_opacity)
        }
    }

    fn dlg_head(&self, look: &Look, t: &str) -> gpui::Div {
        look.dheader(t).mt(px(look.us * 8.0)).mb(px(look.us * -5.0))
    }

    pub(crate) fn dlg_labeled_pub(&self, look: &Look, label: &str, w: gpui::Div) -> gpui::Div {
        self.dlg_labeled(look, label, w)
    }

    pub(crate) fn dlg_window_pub(&self, cx: &mut Context<Self>, look: &Look, title: &str, w: f32, h: f32, body: gpui::Div) -> gpui::Div {
        self.dlg_window(cx, look, title, w, h, &[""], 0, body)
    }

    fn dlg_two(&self, look: &Look, a: gpui::Div, b: gpui::Div) -> gpui::Div {
        let _ = look;
        div().flex().flex_row().gap(px(look.us * 8.0)).child(div().flex_1().min_w(px(0.0)).child(a)).child(div().flex_1().min_w(px(0.0)).child(b))
    }

    fn dlg_labeled(&self, look: &Look, label: &str, w: gpui::Div) -> gpui::Div {
        div().flex().flex_col().gap(px(look.us * 2.0)).child(look.dlabel(label)).child(w)
    }

    /// The overlay with the dialog that is open
    pub(crate) fn dlg_overlay(&self, dk: bool, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dlg = self.dlg.as_ref()?;
        let look = self.rp_look(dk);
        let us = look.us;
        let win = match dlg.kind {
            DlgKind::ParaAdv => self.dlg_para_window(cx, &look, dlg),
            DlgKind::Hyperlink => self.dlg_link_window(cx, &look, dlg),
            DlgKind::TableAdv => self.dlg_table_window(cx, &look, dlg),
            DlgKind::ImageAdv => self.dlg_image_window(cx, &look, dlg),
            DlgKind::Colour => self.dlg_colour_window(cx, &look, dlg),
            DlgKind::PageSize => self.dlg_pagesize_window(cx, &look),
            DlgKind::PageMargins => self.dlg_margins_window(cx, &look),
            DlgKind::SplitCells => self.dlg_split_window(cx, &look),
            DlgKind::Columns => self.dlg_columns_window(cx, &look),
            DlgKind::LineNumbers => self.dlg_line_numbers_window(cx, &look),
            DlgKind::NewFormat => self.dlg_new_format_window(cx, &look),
            DlgKind::SaveTemplate => self.dlg_template_window(cx, &look),
        };
        let _ = us;
        let base = div().absolute().inset_0()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // The title bar holds the dialog; it follows the pointer and stays inside the window
            .on_mouse_move(cx.listener(|t, e: &gpui::MouseMoveEvent, _, cx| {
                if let Some((mx, my, x0, y0, w, h)) = t.dlg_grab {
                    let (vw, vh) = t.win_wh.get();
                    let x = (x0 + f32::from(e.position.x) - mx).clamp(0.0, (vw - w).max(0.0));
                    let y = (y0 + f32::from(e.position.y) - my).clamp(0.0, (vh - h).max(0.0));
                    t.dlg_pos = Some((x, y));
                    cx.notify();
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|t, _, _, _| t.dlg_grab = None));
        Some(match self.dlg_pos {
            None => base.flex().items_center().justify_center().child(win),
            Some((x, y)) => base.child(div().absolute().left(px(x)).top(px(y)).child(win)),
        })
    }

    fn dlg_para_window(&self, cx: &mut Context<Self>, look: &Look, dlg: &Dlg) -> gpui::Div {
        let us = look.us;
        let g = px(us * 8.0);
        let body = match dlg.tab {
            0 => {
                let mut b = div().flex().flex_col().gap(g);
                // The outline level follows the heading level of the style; Euro-Office greys the
                // box for a paragraph that is not a heading
                let level = match self.rp_para().map(|p| p.style) {
                    Some(typeset::ParaStyle::Heading(n)) => format!("{} {}", ui::t!("dlg_level"), n),
                    _ => ui::t!("dlg_basic_text").to_string(),
                };
                let outline = div().h(px(us * 22.0)).px(px(us * 8.0)).flex().items_center().justify_between()
                    .border_1().border_color(look.c.control_border).rounded(px(2.0)).opacity(look.c.disabled_opacity)
                    .text_size(px(us * 11.0)).text_color(look.c.text)
                    .child(SharedString::from(level))
                    .child(div().text_size(px(us * 8.0)).text_color(look.c.text2).child("\u{25BE}"));
                b = b.child(self.dlg_two(look,
                    self.dlg_labeled(look, ui::t!("rp_alignment"), self.rp_combo_box(cx, look, "d-align", None)),
                    self.dlg_labeled(look, ui::t!("dlg_outline_level"), outline)));
                b = b.child(self.dlg_head(look, ui::t!("rp_indents")));
                b = b.child(div().flex().flex_row().gap(px(us * 4.0))
                    .child(self.dlg_labeled(look, ui::t!("rp_left"), self.rp_spin(cx, look, "d-il", None)).w(px(us * 84.0)))
                    .child(self.dlg_labeled(look, ui::t!("rp_right"), self.rp_spin(cx, look, "d-ir", None)).w(px(us * 84.0)))
                    .child(self.dlg_labeled(look, ui::t!("rp_special"), self.rp_combo_box(cx, look, "d-sp", None)).w(px(us * 84.0)))
                    .child(self.dlg_labeled(look, "\u{00A0}", self.rp_spin(cx, look, "d-isp", None)).w(px(us * 84.0))));
                b = b.child(self.dlg_head(look, ui::t!("rp_spacing")));
                b = b.child(div().flex().flex_row().gap(px(us * 4.0))
                    .child(self.dlg_labeled(look, ui::t!("rp_before"), self.rp_spin(cx, look, "d-sb", None)).w(px(us * 84.0)))
                    .child(self.dlg_labeled(look, ui::t!("rp_after"), self.rp_spin(cx, look, "d-sa", None)).w(px(us * 84.0)))
                    .child(self.dlg_labeled(look, ui::t!("rp_line_spacing"), self.rp_combo_box(cx, look, "d-lt", None)).w(px(us * 84.0)))
                    .child(self.dlg_labeled(look, "\u{00A0}", self.rp_spin(cx, look, "d-ls", None)).w(px(us * 84.0))));
                b = b.child(self.rp_check(cx, look, "d-same", ui::t!("rp_same_style")));
                b = b.child(self.dlg_head(look, ui::t!("rp_direction")));
                b = b.child(div().flex().flex_row().gap(px(us * 24.0))
                    .child(self.rp_radio(cx, look, "d-dir-0", ui::t!("rp_ltr")))
                    .child(self.rp_radio(cx, look, "d-dir-1", ui::t!("rp_rtl"))));
                b
            }
            1 => {
                let mut b = div().flex().flex_col().gap(g);
                b = b.child(div().flex().flex_row().gap(g)
                    .child(div().flex().flex_col().w(px(us * 219.0)).flex_none().gap(g)
                        .child(self.rp_check(cx, look, "d-pbb", ui::t!("rp_break_before")))
                        .child(self.rp_check(cx, look, "d-widow", ui::t!("rp_widow"))))
                    .child(div().flex().flex_col().flex_1().min_w(px(0.0)).gap(g)
                        .child(self.rp_check(cx, look, "d-keeplines", ui::t!("rp_keep_lines")))
                        .child(self.rp_check(cx, look, "d-keepnext", ui::t!("rp_keep_next")))));
                b
            }
            2 => {
                let mut b = div().flex().flex_col().gap(g);
                b = b.child(div().flex().flex_row().items_center().gap(g)
                    .child(look.dlabel(ui::t!("rp_border_size")))
                    .child(self.rp_combo_box(cx, look, "d-bw", Some(110.0))));
                b = b.child(look.dlabel(ui::t!("dlg_border_desc")));
                let on = |k: &str| self.dn(k) > 0.5;
                // The diagram: a box with a button on each side; a side that is on draws its line
                // in the width chosen above
                let wpx = BORDER_W.get(self.dn("d-bw") as usize).copied().unwrap_or(0.5).max(0.5) * us * 1.4;
                let line = look.c.text;
                let mut diagram = div().relative().w(px(us * 200.0)).h(px(us * 170.0)).flex_none().bg(look.c.toolbar).border_1().border_color(look.c.control_border);
                if on("d-bt") { diagram = diagram.child(div().absolute().top(px(us * 6.0)).left(px(us * 6.0)).right(px(us * 6.0)).h(px(wpx)).bg(line)); }
                if on("d-bb") { diagram = diagram.child(div().absolute().bottom(px(us * 6.0)).left(px(us * 6.0)).right(px(us * 6.0)).h(px(wpx)).bg(line)); }
                if on("d-bl") { diagram = diagram.child(div().absolute().left(px(us * 6.0)).top(px(us * 6.0)).bottom(px(us * 6.0)).w(px(wpx)).bg(line)); }
                if on("d-br") { diagram = diagram.child(div().absolute().right(px(us * 6.0)).top(px(us * 6.0)).bottom(px(us * 6.0)).w(px(wpx)).bg(line)); }
                // The four edges of the diagram take a press as well as the buttons do
                for (id, zone) in [
                    ("d-bt", div().absolute().top(px(0.0)).left(px(0.0)).right(px(0.0)).h(px(us * 20.0))),
                    ("d-bb", div().absolute().bottom(px(0.0)).left(px(0.0)).right(px(0.0)).h(px(us * 20.0))),
                    ("d-bl", div().absolute().left(px(0.0)).top(px(us * 20.0)).bottom(px(us * 20.0)).w(px(us * 20.0))),
                    ("d-br", div().absolute().right(px(0.0)).top(px(us * 20.0)).bottom(px(us * 20.0)).w(px(us * 20.0))),
                ] {
                    diagram = diagram.child(zone.id(SharedString::from(format!("dgm-{id}"))).cursor_pointer()
                        .on_click(cx.listener(move |t, _, _, cx| { t.rp_press_pub(id); cx.notify() })));
                }
                let mut side = |id: &'static str, edges: [bool; 6], tip: &'static str| self.rp_tool(cx, look, id, crate::rpanel::border_glyph_pub(look, edges), on(id), tip);
                // The sample text of the preview: two blocks of grey lines, as Euro-Office draws them
                for (top, n) in [(22.0, 6usize), (84.0, 7usize)] {
                    for i in 0..n {
                        diagram = diagram.child(div().absolute().left(px(us * 22.0)).right(px(us * 22.0)).top(px(us * (top + 8.0 * i as f32))).h(px(1.0)).bg(look.c.divider));
                    }
                }
                b = b.child(div().flex().flex_row().items_start()
                    .child(diagram)
                    .child(div().flex_1())
                    .child(div().flex().flex_col().gap(px(us * 6.0))
                        .child(side("d-bt", [true, false, false, false, false, false], ui::t!("rp_tip_top")))
                        .child(side("d-bl", [false, true, false, false, false, false], ui::t!("rp_tip_left")))
                        .child(side("d-bb", [false, false, true, false, false, false], ui::t!("rp_tip_bottom")))
                        .child(side("d-br", [false, false, false, true, false, false], ui::t!("rp_tip_right")))));
                b = b.child(self.rp_colour_button(cx, look, "d-fill", ui::t!("rp_back_colour")));
                b
            }
            3 => {
                let mut b = div().flex().flex_col().gap(g);
                b = b.child(self.dlg_head(look, ui::t!("rp_effects")));
                b = b.child(div().flex().flex_row().gap(g)
                    .child(div().flex().flex_col().w(px(us * 147.0)).flex_none().gap(g)
                        .child(self.rp_check(cx, look, "d-strike", ui::t!("rp_strikethrough")))
                        .child(self.rp_check(cx, look, "d-sup", ui::t!("rp_superscript"))))
                    .child(div().flex().flex_col().flex_1().min_w(px(0.0)).gap(g)
                        .child(self.rp_check(cx, look, "d-sub", ui::t!("rp_subscript")))
                        .child(self.rp_check(cx, look, "d-caps", ui::t!("rp_all_caps")))));
                b = b.child(self.dlg_head(look, ui::t!("rp_spacing")));
                b = b.child(self.dlg_labeled(look, ui::t!("rp_spacing"), self.rp_spin(cx, look, "d-cs", Some(98.0))));
                b
            }
            _ => {
                let mut b = div().flex().flex_col().gap(g);
                b = b.child(div().flex().flex_row().gap(px(us * 12.0)).items_end().mt(px(us * 8.0))
                    .child(self.dlg_labeled(look, ui::t!("rp_tab_position"), self.rp_spin(cx, look, "d-tabpos", Some(108.0))))
                    .child(self.dlg_labeled(look, ui::t!("rp_alignment"), self.rp_combo_box(cx, look, "d-tabal", Some(108.0))))
                    .child(self.dlg_labeled(look, ui::t!("rp_leader"), self.rp_combo_box(cx, look, "d-tablead", Some(108.0)))));
                // The list of the stops
                let c = look.c;
                let mut list = div().h(px(us * 116.0)).w_full().border_1().border_color(c.control_border).rounded(px(2.0)).flex().flex_col().overflow_hidden();
                if dlg.tabs.is_empty() {
                    list = list.child(div().flex_1().flex().items_center().justify_center().text_size(px(us * 11.0)).text_color(c.text3).child(ui::t!("rp_no_tabs")));
                }
                for (i, (pos, al, lead)) in dlg.tabs.iter().enumerate() {
                    let on = dlg.tab_sel == Some(i);
                    let al_t = Self::dlg_items("d-tabal").into_iter().find(|(k, _)| k == al).map(|(_, l)| l).unwrap_or("");
                    let ld_t = Self::dlg_items("d-tablead").into_iter().find(|(k, _)| k == lead).map(|(_, l)| l).unwrap_or("");
                    list = list.child(div().id(SharedString::from(format!("dlg-tabrow-{i}"))).h(px(us * 22.0)).px(px(us * 8.0)).flex().flex_row().items_center().gap(px(us * 16.0))
                        .text_size(px(us * 11.0)).text_color(c.text).cursor_pointer().bg(if on { c.pressed } else { gpui::transparent_black().into() })
                        .hover(move |s| s.bg(c.hover))
                        .child(SharedString::from(format!("{} {}", crate::rpanel::num_text(*pos), ui::t!("rp_cm"))))
                        .child(SharedString::from(al_t.to_string()))
                        .child(SharedString::from(ld_t.to_string()))
                        .on_click(cx.listener(move |t, _, _, cx| {
                            if let Some(d) = t.dlg.as_mut() {
                                d.tab_sel = Some(i);
                            }
                            cx.notify()
                        })));
                }
                b = b.child(list);
                let btn = |id: &'static str, label: &str, cx: &mut Context<Self>| {
                    div().id(SharedString::from(format!("dlg-{id}"))).flex_1().h(px(us * 22.0)).flex().items_center().justify_center()
                        .border_1().border_color(c.control_border).rounded(px(us * 4.0)).text_size(px(us * 11.0)).text_color(c.text).cursor_pointer()
                        .hover(move |s| s.bg(c.hover)).child(SharedString::from(label.to_string()))
                        .on_click(cx.listener(move |t, _, _, cx| {
                            t.dlg_tab_action(id);
                            cx.notify()
                        }))
                };
                b = b.child(div().flex().flex_row().gap(px(us * 12.0))
                    .child(btn("tab-add", ui::t!("rp_specify"), cx))
                    .child(btn("tab-del", ui::t!("rp_remove"), cx))
                    .child(btn("tab-clear", ui::t!("rp_remove_all"), cx)));
                b
            }
        };
        let tabs = [ui::t!("rp_tab_indents"), ui::t!("rp_tab_breaks"), ui::t!("rp_tab_borders"), ui::t!("rp_tab_font"), ui::t!("rp_tab_tabs")];
        self.dlg_window(cx, look, ui::t!("rp_para_dialog_title"), 558.0, 498.0, &tabs, dlg.tab, body)
    }

    /// Specify / Remove / Remove all on the tab stops of the paragraph dialog
    pub(crate) fn dlg_tab_action(&mut self, id: &str) {
        self.rp_commit();
        let pos = self.dn("d-tabpos");
        let al = self.dn("d-tabal") as u8;
        let lead = self.dn("d-tablead") as u8;
        let Some(d) = self.dlg.as_mut() else { return };
        match id {
            "tab-add" => {
                // A stop at the same place is replaced
                d.tabs.retain(|(p, _, _)| (p - pos).abs() > 0.005);
                d.tabs.push((pos, al, lead));
                d.tabs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            }
            "tab-del" => {
                if let Some(i) = d.tab_sel.take() {
                    if i < d.tabs.len() {
                        d.tabs.remove(i);
                    }
                }
            }
            _ => {
                d.tabs.clear();
                d.tab_sel = None;
            }
        }
    }

    fn dlg_link_window(&self, cx: &mut Context<Self>, look: &Look, dlg: &Dlg) -> gpui::Div {
        let us = look.us;
        let c = look.c;
        let g = px(us * 8.0);
        let internal = self.dn("d-hlk") > 0.5;
        let mut b = div().flex().flex_col().gap(px(us * 7.0));
        let _ = g;
        // The two kinds of link are a pair of joined buttons, as in Euro-Office
        let seg = |id: &'static str, label: &str, w: f32, on: bool, left: bool, cx: &mut Context<Self>| {
            let d = div().id(SharedString::from(format!("rpr-{id}"))).w(px(us * w)).h(px(us * 22.0)).flex().items_center().justify_center()
                .border_1().border_color(c.control_border).text_size(px(us * 11.0)).text_color(c.text).cursor_pointer()
                .bg(if on { c.pressed } else { c.toolbar }).hover(move |s| s.bg(if on { c.pressed } else { c.hover }))
                .child(SharedString::from(label.to_string()))
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.rp_toggle(id);
                    cx.notify()
                }));
            if left { d.rounded_l(px(2.0)) } else { d.rounded_r(px(2.0)) }
        };
        b = b.child(div().flex().flex_row()
            .child(seg("d-hlk-0", ui::t!("rp_link_web"), 83.0, !internal, true, cx))
            .child(seg("d-hlk-1", ui::t!("rp_link_place"), 94.0, internal, false, cx)));
        if internal {
            // The bookmarks of the document
            let mut list = div().h(px(us * 110.0)).w_full().border_1().border_color(c.control_border).rounded(px(2.0)).flex().flex_col().overflow_hidden();
            let names = self.doc.bookmark_names();
            if names.is_empty() {
                list = list.child(div().p(px(us * 8.0)).text_size(px(us * 11.0)).text_color(c.text3).child(ui::t!("no_bookmarks_yet")));
            }
            let now = dlg.s.get("s-anchor").cloned().unwrap_or_default();
            for (i, name) in names.into_iter().enumerate() {
                let on = name == now;
                let n2 = name.clone();
                list = list.child(div().id(SharedString::from(format!("dlg-bm-{i}"))).h(px(us * 22.0)).px(px(us * 8.0)).flex().items_center()
                    .text_size(px(us * 11.0)).text_color(c.text).cursor_pointer().bg(if on { c.pressed } else { gpui::transparent_black().into() })
                    .hover(move |s| s.bg(c.hover)).child(SharedString::from(name))
                    .on_click(cx.listener(move |t, _, _, cx| {
                        t.dlg_set_text("s-anchor", n2.clone());
                        cx.notify()
                    })));
            }
            b = b.child(self.dlg_labeled(look, ui::t!("bookmarks"), list));
        } else {
            // The address box has Euro-Office's desktop button at its right end: it picks a file
            let pick = div().id("dlg-url-file").absolute().right(px(us * 1.0)).top(px(us * 1.0)).w(px(us * 22.0)).h(px(us * 22.0)).flex().items_center().justify_center()
                .cursor_pointer().hover(move |s| s.bg(c.hover))
                .child(gpui::svg().path("icons/open.svg").size(px(us * 16.0)).text_color(c.icon))
                .on_click(cx.listener(|t, _, _, cx| {
                    if let Some(p) = rfd::FileDialog::new().pick_file() {
                        t.dlg_set_text("s-url", p.to_string_lossy().to_string());
                    }
                    cx.notify()
                }));
            let url = div().relative().child(self.rp_text_field_ph(cx, look, "s-url", ui::t!("rp_link_url_ph")).h(px(us * 24.0))).child(pick);
            b = b.child(self.dlg_labeled(look, ui::t!("rp_link_to_url"), url));
        }
        b = b.child(self.dlg_labeled(look, ui::t!("rp_display"), self.rp_text_field(cx, look, "s-disp").h(px(us * 24.0))));
        b = b.child(self.dlg_labeled(look, ui::t!("rp_screen_tip"), self.rp_text_field(cx, look, "s-tip").h(px(us * 24.0))));
        self.dlg_window(cx, look, ui::t!("rp_link_settings"), 350.0, 432.0, &[""], 0, b)
    }

    fn dlg_table_window(&self, cx: &mut Context<Self>, look: &Look, dlg: &Dlg) -> gpui::Div {
        let us = look.us;
        let g = px(us * 8.0);
        let body = match dlg.tab {
            0 => {
                let usepct = self.dn("d-usepct") > 0.5;
                let mut b = div().flex().flex_col().gap(g);
                b = b.child(self.dlg_head(look, ui::t!("rp_table_size")));
                b = b.child(div().flex().flex_row().gap(g).items_center()
                    .child(self.rp_check(cx, look, "d-usepct", ui::t!("rp_pref_width_pct")))
                    .child(if usepct { self.rp_spin(cx, look, "d-pct", Some(90.0)) } else { self.rp_spin(cx, look, "d-w", Some(90.0)) }));
                b = b.child(self.rp_check(cx, look, "d-autofit", ui::t!("rp_autofit")));
                b = b.child(self.dlg_head(look, ui::t!("rp_default_margins")));
                b = b.child(div().flex().flex_row().gap(px(us * 41.0))
                    .child(self.dlg_labeled(look, ui::t!("rp_top"), self.rp_spin(cx, look, "d-mt", None)).w(px(us * 84.0)))
                    .child(self.dlg_labeled(look, ui::t!("rp_left"), self.rp_spin(cx, look, "d-ml", None)).w(px(us * 84.0))));
                b = b.child(div().flex().flex_row().gap(px(us * 41.0))
                    .child(self.dlg_labeled(look, ui::t!("rp_bottom"), self.rp_spin(cx, look, "d-mb", None)).w(px(us * 84.0)))
                    .child(self.dlg_labeled(look, ui::t!("rp_right"), self.rp_spin(cx, look, "d-mr", None)).w(px(us * 84.0))));
                b
            }
            1 => {
                let mut b = div().flex().flex_col().gap(g);
                b = b.child(look.dheader(ui::t!("rp_alignment")));
                b = b.child(div().flex().flex_row().gap(g)
                    .child(self.dlg_labeled(look, ui::t!("rp_alignment"), self.rp_combo_box(cx, look, "d-tbalign", Some(110.0))))
                    .child(self.dlg_labeled(look, ui::t!("rp_indent_left"), self.rp_spin(cx, look, "d-tbind", Some(110.0)))));
                b
            }
            _ => {
                let mut b = div().flex().flex_col().gap(g);
                b = b.child(self.dlg_labeled(look, ui::t!("rp_alt_title"), self.rp_text_field(cx, look, "s-alttitle")));
                b = b.child(self.dlg_labeled(look, ui::t!("rp_alt_desc"), self.rp_text_field(cx, look, "s-altdesc")));
                b
            }
        };
        let tabs = [ui::t!("rp_tab_table"), ui::t!("rp_tab_tbl_position"), ui::t!("rp_tab_alt")];
        self.dlg_window(cx, look, ui::t!("rp_table_dialog_title"), 528.0, 440.0, &tabs, dlg.tab, body)
    }

    fn dlg_image_window(&self, cx: &mut Context<Self>, look: &Look, dlg: &Dlg) -> gpui::Div {
        let _ = dlg;
        let us = look.us;
        let g = px(us * 8.0);
        let mut b = div().flex().flex_col().gap(g);
        b = b.child(look.dheader(ui::t!("rp_size")));
        b = b.child(div().flex().flex_row().gap(g)
            .child(self.dlg_labeled(look, ui::t!("rp_width"), self.rp_spin(cx, look, "d-w", Some(110.0))))
            .child(self.dlg_labeled(look, ui::t!("rp_height"), self.rp_spin(cx, look, "d-h", Some(110.0)))));
        b = b.child(self.rp_check(cx, look, "d-keep", ui::t!("rp_keep_ratio")));
        let tabs = [ui::t!("rp_tab_size")];
        self.dlg_window(cx, look, ui::t!("rp_image_dialog_title"), 380.0, 260.0, &tabs, 0, b)
    }

    /// The split cell window (InsertTableDialog.js with split): the columns and the rows
    fn dlg_split_window(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let us = look.us;
        let row = |this: &Self, cx: &mut Context<Self>, label: &str, id: &'static str| {
            div().flex().flex_row().items_center().justify_between()
                .child(div().w(px(us * 130.0)).child(look.dlabel(label)))
                .child(this.rp_spin(cx, look, id, Some(64.0)))
        };
        let b = div().flex().flex_col().gap(px(us * 10.0)).pt(px(us * 8.0))
            .child(row(self, cx, ui::t!("dlg_col_count"), "d-sc"))
            .child(row(self, cx, ui::t!("dlg_row_count"), "d-sr"));
        self.dlg_window_scroll(cx, look, ui::t!("dlg_split_cell"), 230.0, 178.0, &[""], 0, b, false)
    }

    /// The page size dialog (PageSizeDialog.js): the preset, the width and the height
    fn dlg_pagesize_window(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let g = px(look.us * 8.0);
        let mut b = div().flex().flex_col().gap(g);
        b = b.child(self.dlg_labeled(look, ui::t!("dlg_preset"), self.rp_combo_box(cx, look, "d-ppre", None)));
        b = b.child(div().flex().flex_row().gap(g)
            .child(self.dlg_labeled(look, ui::t!("rp_width"), self.rp_spin(cx, look, "d-pw", None)).flex_1().min_w(px(0.0)))
            .child(self.dlg_labeled(look, ui::t!("rp_height"), self.rp_spin(cx, look, "d-ph", None)).flex_1().min_w(px(0.0))));
        self.dlg_window_scroll(cx, look, ui::t!("dlg_page_size"), 215.0, 196.0, &[""], 0, b, false)
    }

    /// The margins dialog (PageMarginsDialog.js) without the gutter and the mirrored pages,
    /// which the page setup of the document has no place for
    fn dlg_margins_window(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        let g = px(us * 8.0);
        let spin = |this: &Self, cx: &mut Context<Self>, label: &str, id: &'static str| {
            this.dlg_labeled(look, label, this.rp_spin(cx, look, id, None).h(px(us * 24.0))).flex_1().min_w(px(0.0))
        };
        let mut left = div().flex().flex_col().gap(g).w(px(us * 180.0));
        left = left.child(look.dheader(ui::t!("dlg_margins")));
        left = left.child(div().flex().flex_row().gap(g).child(spin(self, cx, ui::t!("dlg_mg_top"), "d-gt")).child(spin(self, cx, ui::t!("rp_bottom"), "d-gb")));
        left = left.child(div().flex().flex_row().gap(g).child(spin(self, cx, ui::t!("rp_left"), "d-gl")).child(spin(self, cx, ui::t!("rp_right"), "d-gr")));
        left = left.child(look.dheader(ui::t!("dlg_print_orient")).mt(px(us * 6.0)));
        left = left.child(self.rp_combo_box_h(cx, look, "d-gor", None, 24.0));
        if let Some(e) = self.margins_error() {
            left = left.child(div().text_size(px(us * 11.0)).text_color(gpui::rgb(0xCB2431)).child(e));
        }
        // The preview as sdkjs draws it (SetDrawImagePreviewMargins): a 162 x 120 canvas inside a
        // 1 px border, the page fitted into it with a 10 px offset, white with a black outline,
        // and lines of text one pixel thick every two pixels in groups of four
        let (pw, ph) = (self.dn("d-gw").max(0.1), self.dn("d-gh").max(0.1));
        let (w_px, h_px, off) = (142.0f32, 100.0f32, 10.0f32);
        let (pgw, pgh, pgx, pgy) = if pw / ph > w_px / h_px {
            let h = (w_px / (pw / ph)).floor();
            (w_px, h, off, off + ((h_px - h) / 2.0).floor())
        } else {
            let w = (h_px * (pw / ph)).floor();
            (w, h_px, off + ((w_px - w) / 2.0).floor(), off)
        };
        let black = gpui::black();
        let rect = |x: f32, y: f32, w: f32, h: f32| div().absolute().left(px(us * x)).top(px(us * y)).w(px(us * w)).h(px(us * h)).bg(black);
        let mut canvas = div().relative().w(px(us * 162.0)).h(px(us * 120.0)).child(
            div().absolute().left(px(us * pgx)).top(px(us * pgy)).w(px(us * (pgw + 1.0))).h(px(us * (pgh + 1.0)))
                .bg(gpui::white()).border_1().border_color(black));
        let l = pgx + (self.dn("d-gl").abs() * pgw / pw).floor();
        let t = pgy + (self.dn("d-gt").abs() * pgh / ph).floor();
        let r = pgx + pgw - (self.dn("d-gr").abs() * pgw / pw).floor();
        let b = pgy + pgh - (self.dn("d-gb").abs() * pgh / ph).floor();
        if l < r && t < b {
            let lf = l + ((r - l) / 8.0).floor();
            let rf = l + ((r - l) / 3.0).floor();
            let mut cur = t;
            'text: loop {
                for (x0, x1) in [(lf, r), (l, r), (l, r), (l, rf)] {
                    canvas = canvas.child(rect(x0, cur, x1 - x0, 1.0));
                    cur += 2.0;
                    if cur >= b {
                        break 'text;
                    }
                }
                cur += 4.0;
                if cur >= b {
                    break;
                }
            }
        }
        let right = div().flex().flex_col().gap(px(us * 2.0)).child(look.dheader(ui::t!("dlg_preview")))
            .child(div().w(px(us * 164.0)).h(px(us * 122.0)).border_1().border_color(c.control_border).child(canvas));
        let body = div().flex().flex_row().gap(px(us * 16.0)).child(left).child(right);
        self.dlg_window_scroll(cx, look, ui::t!("dlg_margins"), 400.0, 300.0, &[""], 0, body, false)
    }
}

/// A length in mm rounded to 0.01 mm, so a size taken from centimetres stays what was typed
fn r2(mm: f32) -> f32 {
    (mm * 100.0).round() / 100.0
}

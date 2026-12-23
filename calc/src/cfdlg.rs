//! Euro-Office's conditional formatting windows: the manager (FormatRulesManagerDlg.js: the
//! rules with what they apply to and how they look, New, Edit, Delete and the arrows) and the
//! rule editor (FormatRulesEditDlg.js: the category of the rule, its condition, the format and a
//! preview). The engine has fewer kinds than Euro-Office has rules; the others (text that begins
//! or ends, blanks, errors, time periods, percent, standard deviations) are written as a formula
//! rule that draws the same.

use crate::form::{header, with_caret, Form, FormData};
use crate::*;
use book::{CondKind, CondLook, CondMore, CondOp, CondPeriod, CondRule, CondVo, CondVoKind};
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

/// The colours the editor offers for fonts, fills and scales.
const PALETTE: [&str; 14] = [
    "FF0000", "FFC7CE", "FFEB9C", "FFFF00", "C6EFCE", "00B050", "9BC2E6", "0070C0",
    "F4B084", "7030A0", "BFBFBF", "000000", "FFFFFF", "63BE7B",
];
/// The icon sets of ECMA-376 18.18.42 (ST_IconSetType), in Euro-Office's order of the styles
pub(crate) const ICON_SETS: [&str; 20] = [
    "3Arrows", "3ArrowsGray", "3Flags", "3TrafficLights1", "3TrafficLights2", "3Signs", "3Symbols",
    "3Symbols2", "3Stars", "3Triangles", "4Arrows", "4ArrowsGray", "4RedToBlack", "4Rating",
    "4TrafficLights", "5Arrows", "5ArrowsGray", "5Rating", "5Quarters", "5Boxes",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Cat {
    Value,
    TopBottom,
    Average,
    Text,
    Time,
    Blanks,
    Dup,
    Scale2,
    Scale3,
    Bar,
    Icons,
    Formula,
}

pub(crate) const CATS: [Cat; 12] = [
    Cat::Value, Cat::TopBottom, Cat::Average, Cat::Text, Cat::Time, Cat::Blanks, Cat::Dup,
    Cat::Scale2, Cat::Scale3, Cat::Bar, Cat::Icons, Cat::Formula,
];

impl Cat {
    fn label(self) -> &'static str {
        match self {
            Cat::Value => ui::t!("cfc_value"),
            Cat::TopBottom => ui::t!("cfc_topbottom"),
            Cat::Average => ui::t!("cfc_average"),
            Cat::Text => ui::t!("cfc_text"),
            Cat::Time => ui::t!("cfc_time"),
            Cat::Blanks => ui::t!("cfc_blanks"),
            Cat::Dup => ui::t!("cfc_dup"),
            Cat::Scale2 => ui::t!("cfc_scale2"),
            Cat::Scale3 => ui::t!("cfc_scale3"),
            Cat::Bar => ui::t!("cfc_bar"),
            Cat::Icons => ui::t!("cfc_icons"),
            Cat::Formula => ui::t!("cfc_formula"),
        }
    }

    /// The rules of the category (the second combo box)
    pub(crate) fn rules(self) -> Vec<&'static str> {
        match self {
            Cat::Value => vec![
                ui::t!("cfr_greater"), ui::t!("cfr_greater_eq"), ui::t!("cfr_less"), ui::t!("cfr_less_eq"),
                ui::t!("cfr_equal"), ui::t!("cfr_not_equal"), ui::t!("cfr_between"), ui::t!("cfr_not_between"),
            ],
            Cat::TopBottom => vec![ui::t!("cfr_top"), ui::t!("cfr_bottom")],
            Cat::Average => vec![
                ui::t!("cfr_above"), ui::t!("cfr_below"), ui::t!("cfr_eq_above"), ui::t!("cfr_eq_below"),
                ui::t!("cfr_1above"), ui::t!("cfr_1below"), ui::t!("cfr_2above"), ui::t!("cfr_2below"),
                ui::t!("cfr_3above"), ui::t!("cfr_3below"),
            ],
            Cat::Text => vec![ui::t!("cfr_contains"), ui::t!("cfr_not_contains"), ui::t!("cfr_begins"), ui::t!("cfr_ends")],
            Cat::Time => vec![
                ui::t!("cfr_yesterday"), ui::t!("cfr_today"), ui::t!("cfr_tomorrow"), ui::t!("cfr_last7"),
                ui::t!("cfr_last_week"), ui::t!("cfr_this_week"), ui::t!("cfr_next_week"),
                ui::t!("cfr_last_month"), ui::t!("cfr_this_month"), ui::t!("cfr_next_month"),
            ],
            Cat::Blanks => vec![ui::t!("cfr_blanks"), ui::t!("cfr_not_blanks"), ui::t!("cfr_errors"), ui::t!("cfr_not_errors")],
            Cat::Dup => vec![ui::t!("cfr_duplicate"), ui::t!("cfr_unique")],
            _ => vec![],
        }
    }

    fn has_format(self) -> bool {
        !matches!(self, Cat::Scale2 | Cat::Scale3 | Cat::Bar | Cat::Icons)
    }
}

/// The ids of the entries of Euro-Office's Conditional Formatting menu that open the rule
/// window with a category (row) and a rule (column) chosen.
pub(crate) const CFP: [[&str; 10]; 7] = [
    ["cfp-0-0", "cfp-0-1", "cfp-0-2", "cfp-0-3", "cfp-0-4", "cfp-0-5", "cfp-0-6", "cfp-0-7", "", ""],
    ["cfp-1-0", "cfp-1-1", "cfp-1-2", "cfp-1-3", "", "", "", "", "", ""],
    ["cfp-2-0", "cfp-2-1", "cfp-2-2", "cfp-2-3", "cfp-2-4", "cfp-2-5", "cfp-2-6", "cfp-2-7", "cfp-2-8", "cfp-2-9"],
    ["cfp-3-0", "cfp-3-1", "cfp-3-2", "cfp-3-3", "", "", "", "", "", ""],
    ["cfp-4-0", "cfp-4-1", "cfp-4-2", "cfp-4-3", "cfp-4-4", "cfp-4-5", "cfp-4-6", "cfp-4-7", "cfp-4-8", "cfp-4-9"],
    ["cfp-5-0", "cfp-5-1", "cfp-5-2", "cfp-5-3", "", "", "", "", "", ""],
    ["cfp-6-0", "cfp-6-1", "", "", "", "", "", "", "", ""],
];

/// The data bar presets of Euro-Office's gallery (sdkjs `aDataBarStyles`): six colours as
/// gradient bars, then the same as solid bars.
const BAR_COLOURS: [u32; 6] = [0x638EC6, 0x63C384, 0xFF555A, 0xFFB628, 0x008AEF, 0xD6007B];

/// The colour scale presets (sdkjs `aColorScaleStyles`): lowest colour, optional middle colour
/// (50th percentile), highest colour.
const SCALE_PRESETS: [(u32, Option<u32>, u32); 12] = [
    (0xF8696B, Some(0xFFEB84), 0x63BE7B), (0x63BE7B, Some(0xFFEB84), 0xF8696B),
    (0xF8696B, Some(0xFCFCFF), 0x63BE7B), (0x63BE7B, Some(0xFCFCFF), 0xF8696B),
    (0xF8696B, Some(0xFCFCFF), 0x5A8AC6), (0x5A8AC6, Some(0xFCFCFF), 0xF8696B),
    (0xF8696B, None, 0xFCFCFF), (0xFCFCFF, None, 0xF8696B),
    (0xFCFCFF, None, 0x63BE7B), (0x63BE7B, None, 0xFCFCFF),
    (0xFFEF9C, None, 0x63BE7B), (0x63BE7B, None, 0xFFEF9C),
];

/// The groups of the icon set gallery, in Euro-Office's order (Toolbar.js): the caption and
/// the sets of the group.
const ICON_GROUPS: [(&str, &[&str]); 4] = [
    ("cfm_icons_directional", &["3Arrows", "3ArrowsGray", "3Triangles", "4ArrowsGray", "4Arrows", "5ArrowsGray", "5Arrows"]),
    ("cfm_icons_shapes", &["3TrafficLights1", "3TrafficLights2", "3Signs", "4TrafficLights", "4RedToBlack"]),
    ("cfm_icons_indicators", &["3Symbols", "3Symbols2", "3Flags"]),
    ("cfm_icons_rating", &["3Stars", "4Rating", "5Quarters", "5Rating", "5Boxes"]),
];

fn hex6(v: u32) -> String {
    format!("{v:06X}")
}

/// The rule a preset of the Conditional Formatting menu makes (`kind` is `bar`, `scale` or
/// `icons`, `i` the place in its gallery), with the options it sets.
pub(crate) fn gallery_rule(kind: &str, i: usize) -> Option<(CondKind, book::CondOpts)> {
    match kind {
        "bar" => {
            let c = hex6(*BAR_COLOURS.get(i % 6)?);
            let solid = i >= 6;
            // Euro-Office's bar: lengths 0 to 100, a border in its colour for a gradient bar,
            // red negative bars with their own border colour
            let ext = book::BarExt {
                solid,
                border: !solid,
                border_color: (!solid).then(|| c.clone()),
                neg_fill: Some("FF0000".into()),
                neg_border_color: (!solid).then(|| "FF0000".into()),
                neg_border_own: !solid,
                axis: Some("automatic".into()),
                ..Default::default()
            };
            if i >= 12 {
                return None;
            }
            Some((CondKind::Bar(c), book::CondOpts { min_len: Some(0), max_len: Some(100), bar: Some(Box::new(ext)), ..Default::default() }))
        }
        "scale" => {
            let (lo, mid, hi) = *SCALE_PRESETS.get(i)?;
            Some((CondKind::Scale(hex6(lo), mid.map(hex6), hex6(hi)), Default::default()))
        }
        "icons" => {
            let name = ICON_GROUPS.iter().flat_map(|g| g.1.iter()).nth(i)?;
            Some((CondKind::Icons(name.to_string()), Default::default()))
        }
        _ => None,
    }
}

/// The galleries of the Data bars, Color scales and Icon sets submenus of the Conditional
/// Formatting menu (ids `cfg-<kind>-<place>`).
pub(crate) fn gallery_groups(kind: &str) -> Vec<ui::menu::GalleryGroup> {
    use ui::menu::{GalleryCell, GalleryGroup, Sample};
    let cell = |id: String, sample: Sample| GalleryCell { id: id.into(), sample };
    match kind {
        "bar" => vec![GalleryGroup {
            caption: None,
            cols: 6,
            cell: (34.0, 32.0),
            cells: (0..12).map(|i| cell(format!("cfg-bar-{i}"), Sample::Bar { rgb: BAR_COLOURS[i % 6], solid: i >= 6 })).collect(),
        }],
        "scale" => vec![GalleryGroup {
            caption: None,
            cols: 4,
            cell: (34.0, 32.0),
            cells: SCALE_PRESETS.iter().enumerate().map(|(i, (lo, mid, hi))| {
                // The sample reads from the highest colour to the lowest, as the names of
                // Euro-Office's gallery do (green - yellow - red)
                let mut cols = vec![*hi];
                cols.extend(*mid);
                cols.push(*lo);
                cell(format!("cfg-scale-{i}"), Sample::Scale(cols))
            }).collect(),
        }],
        _ => {
            let mut n = 0;
            ICON_GROUPS.iter().map(|(cap, sets)| GalleryGroup {
                caption: Some(match *cap {
                    "cfm_icons_directional" => ui::t!("cfm_icons_directional"),
                    "cfm_icons_shapes" => ui::t!("cfm_icons_shapes"),
                    "cfm_icons_indicators" => ui::t!("cfm_icons_indicators"),
                    _ => ui::t!("cfm_icons_rating"),
                }.into()),
                cols: 2,
                cell: (108.0, 26.0),
                cells: sets.iter().map(|name| {
                    let k = CondKind::icon_count(name) as usize;
                    // The lowest icon first, as Euro-Office's pictures
                    let glyphs = (0..k).map(|j| {
                        let (g, c) = typeset::look::icon_of(name, j as f64 / (k - 1) as f64);
                        (g.into(), u32::from_str_radix(c, 16).unwrap_or(0))
                    }).collect();
                    n += 1;
                    cell(format!("cfg-icons-{}", n - 1), Sample::Glyphs(glyphs))
                }).collect(),
            }).collect()
        }
    }
}

/// Works the engine's kind out from what the editor says.
pub(crate) fn build_kind(cat: Cat, rule: usize, r1: &str, r2: &str, percent: bool, range: (Pos, Pos), colours: &[String; 3], icons: usize) -> Result<CondKind, String> {
    let tl = range.0.a1();
    let num = |s: &str| s.trim().replace(',', "").parse::<f64>().ok();
    Ok(match cat {
        Cat::Value => {
            let ops = [CondOp::Gt, CondOp::Ge, CondOp::Lt, CondOp::Le, CondOp::Eq, CondOp::Ne];
            if rule < 6 {
                match num(r1) {
                    Some(v) => CondKind::Cmp(ops[rule], v),
                    None => {
                        if r1.trim().is_empty() {
                            return Err(ui::t!("cf_need_value").to_string());
                        }
                        let sym = [">", ">=", "<", "<=", "=", "<>"][rule];
                        CondKind::Formula(format!("{tl}{sym}{}", r1.trim().trim_start_matches('=')))
                    }
                }
            } else {
                match (num(r1), num(r2)) {
                    (Some(a), Some(b)) => CondKind::Between(a.min(b), a.max(b), rule == 7),
                    _ => return Err(ui::t!("cf_need_value").to_string()),
                }
            }
        }
        Cat::TopBottom => {
            let n = num(r1).filter(|n| *n >= 1.0).ok_or_else(|| ui::t!("cf_need_value").to_string())? as u32;
            if percent {
                CondKind::More(CondMore::TopPercent(n, rule == 1))
            } else {
                CondKind::Top(n, rule == 1)
            }
        }
        Cat::Average => match rule {
            0 => CondKind::Avg(false),
            1 => CondKind::Avg(true),
            2 => CondKind::More(CondMore::AvgEx { below: false, equal: true, std: 0 }),
            3 => CondKind::More(CondMore::AvgEx { below: true, equal: true, std: 0 }),
            4 => CondKind::More(CondMore::AvgEx { below: false, equal: false, std: 1 }),
            5 => CondKind::More(CondMore::AvgEx { below: true, equal: false, std: 1 }),
            6 => CondKind::More(CondMore::AvgEx { below: false, equal: false, std: 2 }),
            7 => CondKind::More(CondMore::AvgEx { below: true, equal: false, std: 2 }),
            8 => CondKind::More(CondMore::AvgEx { below: false, equal: false, std: 3 }),
            _ => CondKind::More(CondMore::AvgEx { below: true, equal: false, std: 3 }),
        },
        Cat::Text => {
            if r1.is_empty() {
                return Err(ui::t!("cf_need_value").to_string());
            }
            match rule {
                0 => CondKind::Text(r1.to_string()),
                1 => CondKind::More(CondMore::NotContains(r1.to_string())),
                2 => CondKind::More(CondMore::Begins(r1.to_string())),
                _ => CondKind::More(CondMore::Ends(r1.to_string())),
            }
        }
        Cat::Time => CondKind::More(CondMore::Period(CondPeriod::ALL[rule.min(CondPeriod::ALL.len() - 1)])),
        Cat::Blanks => CondKind::More(match rule {
            0 => CondMore::Blanks(true),
            1 => CondMore::Blanks(false),
            2 => CondMore::Errors(true),
            _ => CondMore::Errors(false),
        }),
        Cat::Dup => CondKind::Dup(rule == 1),
        Cat::Scale2 => CondKind::Scale(colours[0].clone(), None, colours[2].clone()),
        Cat::Scale3 => CondKind::Scale(colours[0].clone(), Some(colours[1].clone()), colours[2].clone()),
        Cat::Bar => CondKind::Bar(colours[0].clone()),
        Cat::Icons => CondKind::Icons(ICON_SETS[icons.min(ICON_SETS.len() - 1)].to_string()),
        Cat::Formula => {
            let f = r1.trim().trim_start_matches('=');
            if f.is_empty() {
                return Err(ui::t!("cf_need_value").to_string());
            }
            CondKind::Formula(f.to_string())
        }
    })
}

/// The reverse: which category, rule and texts show a kind.
pub(crate) fn read_kind(k: &CondKind) -> (Cat, usize, String, String, Option<usize>, [String; 3]) {
    let mut cols = ["F8696B".to_string(), "FFEB84".to_string(), "63BE7B".to_string()];
    let f = |n: f64| format!("{n}");
    match k {
        CondKind::Cmp(op, v) => {
            let i = match op { CondOp::Gt => 0, CondOp::Ge => 1, CondOp::Lt => 2, CondOp::Le => 3, CondOp::Eq => 4, CondOp::Ne => 5 };
            (Cat::Value, i, f(*v), String::new(), None, cols)
        }
        CondKind::Cell(op, v) => {
            let i = match op { CondOp::Gt => 0, CondOp::Ge => 1, CondOp::Lt => 2, CondOp::Le => 3, CondOp::Eq => 4, CondOp::Ne => 5 };
            (Cat::Value, i, format!("={v}"), String::new(), None, cols)
        }
        CondKind::Between(a, b, out) => (Cat::Value, if *out { 7 } else { 6 }, f(*a), f(*b), None, cols),
        CondKind::Text(t) => (Cat::Text, 0, t.clone(), String::new(), None, cols),
        CondKind::Dup(u) => (Cat::Dup, *u as usize, String::new(), String::new(), None, cols),
        CondKind::Top(n, b) => (Cat::TopBottom, *b as usize, n.to_string(), String::new(), None, cols),
        CondKind::Avg(b) => (Cat::Average, *b as usize, String::new(), String::new(), None, cols),
        CondKind::Bar(c) => {
            cols[0] = c.clone();
            (Cat::Bar, 0, String::new(), String::new(), None, cols)
        }
        CondKind::Scale(a, m, b) => {
            cols[0] = a.clone();
            cols[2] = b.clone();
            if let Some(m) = m {
                cols[1] = m.clone();
            }
            (if m.is_some() { Cat::Scale3 } else { Cat::Scale2 }, 0, String::new(), String::new(), None, cols)
        }
        CondKind::Icons(n) => (Cat::Icons, 0, String::new(), String::new(), ICON_SETS.iter().position(|s| s == n), cols),
        CondKind::Graded(b, _) => read_kind(b),
        CondKind::Formula(s) => (Cat::Formula, 0, format!("={s}"), String::new(), None, cols),
        CondKind::More(m) => {
            let none = String::new;
            match m {
                CondMore::TopPercent(n, b) => (Cat::TopBottom, *b as usize, n.to_string(), none(), None, cols),
                CondMore::AvgEx { below, equal, std } => {
                    let i = match (*std, *equal, *below) {
                        (0, _, false) => 2,
                        (0, _, true) => 3,
                        (1, _, false) => 4,
                        (1, _, true) => 5,
                        (2, _, false) => 6,
                        (2, _, true) => 7,
                        (_, _, false) => 8,
                        (_, _, true) => 9,
                    };
                    (Cat::Average, i, none(), none(), None, cols)
                }
                CondMore::NotContains(t) => (Cat::Text, 1, t.clone(), none(), None, cols),
                CondMore::Begins(t) => (Cat::Text, 2, t.clone(), none(), None, cols),
                CondMore::Ends(t) => (Cat::Text, 3, t.clone(), none(), None, cols),
                CondMore::Period(p) => (Cat::Time, CondPeriod::ALL.iter().position(|x| x == p).unwrap_or(0), none(), none(), None, cols),
                CondMore::Blanks(y) => (Cat::Blanks, if *y { 0 } else { 1 }, none(), none(), None, cols),
                CondMore::Errors(y) => (Cat::Blanks, if *y { 2 } else { 3 }, none(), none(), None, cols),
            }
        }
    }
}

// ---- the editor ----

const E_CAT: usize = 0;
const E_RULE: usize = 1;
const E_R1: usize = 2;
const E_R2: usize = 3;
const E_PCT: usize = 4;
const E_BOLD: usize = 5;
const E_ITALIC: usize = 6;
const E_UNDER: usize = 7;
const E_STRIKE: usize = 8;
const E_FONT: usize = 9;
const E_FILL: usize = 10;
const E_C1: usize = 11;
const E_C2: usize = 12;
const E_C3: usize = 13;
const E_PRESET: usize = 14;
const E_CLEAR: usize = 15;
/// The value boxes of the three points of a bar or a scale, then their type combo boxes
const E_V0: usize = 16;
const E_V1: usize = 17;
const E_V2: usize = 18;
const E_T0: usize = 19;
const E_T1: usize = 20;
const E_T2: usize = 21;
/// An icon set: the operator and the type combo boxes of the points 1 to 4 (the value boxes
/// are `E_R1`, `E_R2`, `E_V0` and `E_V1`), and the two check boxes
const E_O1: usize = 22;
const E_I1: usize = 26;
const E_REV: usize = 30;
const E_ONLY: usize = 31;
/// A data bar: the fill type combo box and the check box that shows the bar alone
const E_BFILL: usize = 32;
const E_BONLY: usize = 33;

/// How many text fields a rule window has: two values, three point values and a spare one
/// that takes the keys when the focus is on something that is not a field.
pub(crate) const EDS: usize = 6;

/// Euro-Office's format presets (sdkjs `aFormatStyles`): font colour and fill colour. The sixth
/// one of Euro-Office is a red border, which the rules here cannot hold.
const PRESETS: [(Option<&str>, Option<&str>); 5] = [
    (Some("9C0006"), Some("FFC7CE")),
    (Some("9C5700"), Some("FFEB9C")),
    (Some("006100"), Some("C6EFCE")),
    (None, Some("FFC7CE")),
    (Some("9C0006"), None),
];

/// The kinds a point of a bar or a scale can have, by its place (0 = first, 1 = middle,
/// 2 = last), in Euro-Office's order.
fn vo_kinds(i: usize) -> Vec<CondVoKind> {
    use CondVoKind::*;
    match i {
        0 => vec![Min, Num, Percent, Formula, Percentile],
        1 => vec![Num, Percent, Formula, Percentile],
        _ => vec![Max, Num, Percent, Formula, Percentile],
    }
}

/// The types of a point of an icon set, in Euro-Office's order
const ICON_VO_KINDS: [CondVoKind; 4] = [CondVoKind::Num, CondVoKind::Percent, CondVoKind::Formula, CondVoKind::Percentile];

fn vo_name(k: CondVoKind) -> &'static str {
    match k {
        CondVoKind::Min => ui::t!("cfe_minimum"),
        CondVoKind::Max => ui::t!("cfe_maximum"),
        CondVoKind::Num => ui::t!("cfe_number"),
        CondVoKind::Percent => ui::t!("cfe_percent"),
        CondVoKind::Formula => ui::t!("cfe_formula"),
        CondVoKind::Percentile => ui::t!("cfe_percentile"),
    }
}

pub(crate) struct CfEdit {
    /// The rule that is edited (None for a new one)
    pub(crate) idx: Option<usize>,
    pub(crate) range: (Pos, Pos),
    pub(crate) cat: usize,
    pub(crate) rule: usize,
    pub(crate) percent: bool,
    pub(crate) look: CondLook,
    pub(crate) colours: [String; 3],
    pub(crate) icons: usize,
    /// The points of a bar or a scale: first, middle, last
    pub(crate) vos: [CondVo; 3],
    /// The points of an icon set: one for each icon, the first one (the lowest icon) has no
    /// box in the window
    pub(crate) icon_pts: Vec<CondVo>,
    /// Which list is open: 0 none, 1 category, 2 rule, 3 items/percent, 4 font colour, 5 fill
    /// colour, 6..=8 scale colours, 9 icon set, 10 presets, 11..=13 the type of a point, 21..=24 the operator and 31..=34 the type of a point of an icon set
    pub(crate) menu: u8,
    /// What was said about a value that does not do
    pub(crate) warn: Option<String>,
    /// The manager this window came from, which gets the rule back
    pub(crate) parent: Option<Box<(CfManager, Vec<Editor>)>>,
}

fn default_vos() -> [CondVo; 3] {
    [CondVo::new(CondVoKind::Min, ""), CondVo::new(CondVoKind::Percentile, "50"), CondVo::new(CondVoKind::Max, "")]
}

fn cfe(this: &mut Calc) -> Option<(&mut CfEdit, &mut usize, &mut Vec<Editor>)> {
    match this.form.as_mut() {
        Some(Form { data: FormData::CfEdit(d), focus, eds }) => Some((d, focus, eds)),
        _ => None,
    }
}

impl CfEdit {
    fn cat(&self) -> Cat {
        CATS[self.cat]
    }

    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        match slot {
            E_R1 => 0,
            E_R2 => 1,
            E_V0 => 2,
            E_V1 => 3,
            E_V2 => 4,
            _ => EDS - 1,
        }
    }

    fn three(&self) -> bool {
        self.cat() == Cat::Scale3
    }

    /// The places of the points the window shows: 0 and 2, and 1 for a three colour scale.
    fn points(&self) -> Vec<usize> {
        match self.cat() {
            Cat::Scale3 => vec![0, 1, 2],
            Cat::Scale2 | Cat::Bar => vec![0, 2],
            _ => vec![],
        }
    }

    fn slots(&self) -> Vec<usize> {
        let c = self.cat();
        let mut v = vec![E_CAT];
        if !c.rules().is_empty() { v.push(E_RULE) }
        if matches!(c, Cat::Value | Cat::TopBottom | Cat::Text | Cat::Formula) { v.push(E_R1) }
        if c == Cat::Value && self.rule >= 6 { v.push(E_R2) }
        if c == Cat::TopBottom { v.push(E_PCT) }
        if c.has_format() {
            v.extend([E_PRESET, E_BOLD, E_ITALIC, E_UNDER, E_STRIKE, E_FONT, E_FILL, E_CLEAR]);
        } else if matches!(c, Cat::Scale2 | Cat::Scale3) {
            for i in self.points() {
                v.extend([[E_T0, E_T1, E_T2][i], [E_V0, E_V1, E_V2][i], [E_C1, E_C2, E_C3][i]]);
            }
        } else if c == Cat::Bar {
            v.extend([E_T0, E_V0, E_T2, E_V2, E_C1, E_BFILL, E_BONLY]);
        } else if c == Cat::Icons {
            v.extend([E_C1, E_REV, E_ONLY]);
            for i in (1..self.icon_pts.len().min(5)).rev() {
                v.extend([E_O1 + i - 1, [E_R1, E_R2, E_V0, E_V1][i - 1], E_I1 + i - 1]);
            }
        }
        v
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        let s = self.slots();
        let i = s.iter().position(|x| *x == now).unwrap_or(0);
        s[if back { (i + s.len() - 1) % s.len() } else { (i + 1) % s.len() }]
    }

    /// Makes the bar of one colour (`gradient="0"` of the Excel 2010 extension) or fading.
    fn set_bar_solid(&mut self, solid: bool) {
        let bar = self.look.opts.bar.get_or_insert_with(Default::default);
        bar.solid = solid;
    }

    /// The value boxes of an icon set show the points of the set.
    fn sync_icon_editors(&self, eds: &mut [Editor]) {
        for (i, v) in self.icon_pts.iter().enumerate().skip(1).take(4) {
            if let Some(e) = eds.get_mut(i - 1) {
                *e = Editor::new(&v.val);
            }
        }
    }

    pub(crate) fn step(&mut self, slot: usize, down: bool, eds: &mut [Editor]) {
        let nudge = |v: usize, n: usize| if down { (v + 1).min(n.saturating_sub(1)) } else { v.saturating_sub(1) };
        match slot {
            E_CAT => {
                self.cat = nudge(self.cat, CATS.len());
                self.rule = 0;
                if self.cat() == Cat::Icons {
                    self.sync_icon_editors(eds);
                }
            }
            E_RULE => self.rule = nudge(self.rule, self.cat().rules().len()),
            E_PCT => self.percent = down,
            E_BFILL => self.set_bar_solid(down),
            E_BONLY => self.look.opts.hide_value = down,
            E_REV => self.look.opts.reverse = down,
            E_ONLY => self.look.opts.hide_value = down,
            _ => {}
        }
    }

    /// Sets the colour a palette gave (`None` clears a font or fill colour).
    pub(crate) fn set_colour_pub(&mut self, which: u8, hex: Option<String>) {
        self.set_colour(which, hex)
    }

    fn set_colour(&mut self, which: u8, hex: Option<String>) {
        match which {
            4 => self.look.color = hex,
            5 => self.look.fill = hex,
            6..=8 => {
                if let Some(h) = hex {
                    self.colours[(which - 6) as usize] = h;
                }
            }
            _ => {}
        }
    }

    fn colour_of(&self, which: u8) -> Option<String> {
        match which {
            4 => self.look.color.clone(),
            5 => self.look.fill.clone(),
            6..=8 => Some(self.colours[(which - 6) as usize].clone()),
            _ => None,
        }
    }

    /// An item of the open list was picked.
    fn pick(&mut self, which: u8, key: &str, eds: &mut [Editor]) {
        let n: usize = key.parse().unwrap_or(0);
        match which {
            1 => {
                self.cat = n;
                self.rule = 0;
                if self.cat() == Cat::Icons {
                    self.sync_icon_editors(eds);
                }
            }
            2 => self.rule = n,
            3 => self.percent = key == "1",
            9 => {
                // A set with another number of icons has other points
                let was = CondKind::icon_count(ICON_SETS[self.icons.min(ICON_SETS.len() - 1)]);
                self.icons = n;
                let now = ICON_SETS[n.min(ICON_SETS.len() - 1)];
                if CondKind::icon_count(now) != was || self.icon_pts.len() != was as usize {
                    self.icon_pts = CondKind::Icons(now.to_string()).default_vos();
                    for (i, v) in self.icon_pts.iter().enumerate().skip(1).take(4) {
                        if let Some(e) = eds.get_mut(i - 1) {
                            *e = Editor::new(&v.val);
                        }
                    }
                }
            }
            14 => self.set_bar_solid(n == 1),
            21..=24 => {
                if let Some(v) = self.icon_pts.get_mut((which - 20) as usize) {
                    v.gte = n == 0;
                }
            }
            31..=34 => {
                let i = (which - 30) as usize;
                if let (Some(k), Some(v)) = (ICON_VO_KINDS.get(n).copied(), self.icon_pts.get_mut(i)) {
                    v.kind = k;
                    // A new type gets a usual value when the old one does not do for it
                    let old = eds.get(i - 1).map(|e| e.text().to_string()).unwrap_or_default();
                    let val = if k == CondVoKind::Formula || old.replace(',', "").parse::<f64>().is_ok() {
                        old
                    } else {
                        "0".to_string()
                    };
                    v.val = val.clone();
                    if let Some(e) = eds.get_mut(i - 1) {
                        *e = Editor::new(&val);
                    }
                }
            }
            10 => {
                let (c, f) = PRESETS[n.min(PRESETS.len() - 1)];
                self.look.color = c.map(str::to_string);
                self.look.fill = f.map(str::to_string);
            }
            11..=13 => {
                let i = (which - 11) as usize;
                if let Some(k) = vo_kinds(i).get(n).copied() {
                    self.vos[i].kind = k;
                    // A kind with no value box clears it; a new kind gets a usual value
                    let v = match k {
                        CondVoKind::Min | CondVoKind::Max => "",
                        CondVoKind::Percentile if i == 1 => "50",
                        CondVoKind::Percent | CondVoKind::Percentile => "50",
                        _ => "0",
                    };
                    self.vos[i].val = v.to_string();
                    let e = [2usize, 3, 4][i];
                    if let Some(ed) = eds.get_mut(e) {
                        *ed = Editor::new(v);
                    }
                }
            }
            _ => {}
        }
        self.menu = 0;
    }
}

impl Calc {
    /// Opens the rule editor for a new rule on the selection or for rule `idx`.
    pub(crate) fn open_cf_edit(&mut self, idx: Option<usize>, parent: Option<Box<(CfManager, Vec<Editor>)>>) {
        let rule = match &parent {
            Some(p) => idx.and_then(|i| p.0.rules.get(i).cloned()),
            None => idx.and_then(|i| self.book.sheets[self.active].cond.get(i).cloned()),
        };
        let range = rule.as_ref().map(|r| r.range).unwrap_or_else(|| self.sel_rect());
        let (cat, rl, r1, r2, icons, cols) = match &rule {
            Some(r) => read_kind(&r.kind),
            None => (Cat::Value, 0, String::new(), String::new(), None, ["F8696B".into(), "FFEB84".into(), "63BE7B".into()]),
        };
        // A new rule has no format, as in Euro-Office ("No format set")
        let look = rule.as_ref().map(|r| r.look.clone()).unwrap_or_default();
        let mut vos = default_vos();
        if let Some(CondKind::Graded(_, v)) = rule.as_ref().map(|r| &r.kind) {
            match v.as_slice() {
                [a, b] => {
                    vos[0] = a.clone();
                    vos[2] = b.clone();
                }
                [a, m, b] => {
                    vos[0] = a.clone();
                    vos[1] = m.clone();
                    vos[2] = b.clone();
                }
                _ => {}
            }
        }
        let mut eds = vec![Editor::new(&r1), Editor::new(&r2)];
        eds.extend(vos.iter().map(|v| Editor::new(&v.val)));
        eds.push(Editor::new(""));
        // The points of an icon set go to the boxes 0 to 3 (the first is the lowest icon's)
        let icon_pts = match rule.as_ref().map(|r| &r.kind) {
            Some(CondKind::Graded(b, v)) if matches!(**b, CondKind::Icons(_)) => v.clone(),
            Some(CondKind::Icons(n)) => CondKind::Icons(n.clone()).default_vos(),
            _ => CondKind::Icons(ICON_SETS[0].to_string()).default_vos(),
        };
        if matches!(rule.as_ref().map(|r| &r.kind), Some(k) if matches!(k.visual(), Some(CondKind::Icons(_)))) {
            for (i, v) in icon_pts.iter().enumerate().skip(1).take(4) {
                eds[i - 1] = Editor::new(&v.val);
            }
        }
        self.form = Some(Form {
            eds,
            focus: E_CAT,
            data: FormData::CfEdit(CfEdit {
                idx, range,
                cat: CATS.iter().position(|c| *c == cat).unwrap_or(0),
                rule: rl,
                // A "top percent" rule is edited with its percent box on
                percent: matches!(rule.as_ref().map(|r| &r.kind), Some(CondKind::More(CondMore::TopPercent(..)))),
                look, colours: cols, icons: icons.unwrap_or(0), vos,
                icon_pts,
                menu: 0, warn: None, parent,
            }),
        });
    }

    /// Opens the editor for a new rule with the category and rule already chosen, as the
    /// entries of Euro-Office's Conditional Formatting menu do.
    pub(crate) fn open_cf_edit_preset(&mut self, cat: Cat, rule: usize, percent: bool) {
        self.open_cf_edit(None, None);
        if let Some(Form { data: FormData::CfEdit(d), eds, .. }) = self.form.as_mut() {
            d.cat = CATS.iter().position(|c| *c == cat).unwrap_or(0);
            d.rule = rule;
            d.percent = percent;
            if cat == Cat::TopBottom {
                eds[0] = Editor::new("10");
            }
        }
    }

    /// OK of the editor: puts the rule on the sheet, or back into the manager's list.
    pub(crate) fn cf_edit_ok(&mut self, mut d: CfEdit, eds: Vec<Editor>) {
        let kind = build_kind(d.cat(), d.rule, eds[0].text(), eds[1].text(), d.percent, d.range, &d.colours, d.icons);
        // The points of a bar or a scale
        let kind = kind.and_then(|k| {
            let pts = d.points();
            if pts.is_empty() {
                if let CondKind::Icons(_) = &k {
                    // The points of the icon set: the boxes hold the values of points 1 and up
                    let mut vos = d.icon_pts.clone();
                    for (i, v) in vos.iter_mut().enumerate().skip(1).take(4) {
                        let text = eds[i - 1].text().trim().to_string();
                        match v.kind {
                            CondVoKind::Formula if text.is_empty() => return Err(ui::t!("cf_need_value").to_string()),
                            CondVoKind::Formula => v.val = text.trim_start_matches('=').to_string(),
                            _ => {
                                let n = text.replace(',', "");
                                if n.parse::<f64>().is_err() {
                                    return Err(ui::t!("cf_need_value").to_string());
                                }
                                v.val = n;
                            }
                        }
                    }
                    return Ok(k.with_vos(vos));
                }
                return Ok(k);
            }
            let mut vos = Vec::new();
            for i in pts {
                let v = CondVo { kind: d.vos[i].kind, val: eds[[2usize, 3, 4][i]].text().trim().to_string(), gte: d.vos[i].gte };
                match v.kind {
                    CondVoKind::Min | CondVoKind::Max => vos.push(CondVo { val: String::new(), ..v }),
                    CondVoKind::Formula if v.val.is_empty() => return Err(ui::t!("cf_need_value").to_string()),
                    CondVoKind::Formula => vos.push(CondVo { val: v.val.trim_start_matches('=').to_string(), ..v }),
                    _ => {
                        if v.val.replace(',', "").parse::<f64>().is_err() {
                            return Err(ui::t!("cf_need_value").to_string());
                        }
                        vos.push(CondVo { val: v.val.replace(',', ""), ..v });
                    }
                }
            }
            Ok(k.with_vos(vos))
        });
        let kind = match kind {
            Ok(k) => k,
            Err(w) => {
                d.warn = Some(w);
                self.form = Some(Form { eds, focus: E_R1, data: FormData::CfEdit(d) });
                return;
            }
        };
        // A bar or an icon set keeps its options (what the window has no box for stays as the
        // file had it), without what belongs to the other kind
        let look = if d.cat().has_format() {
            CondLook { opts: Default::default(), ..d.look.clone() }
        } else {
            let mut o = d.look.opts.clone();
            match d.cat() {
                Cat::Icons => {
                    o.min_len = None;
                    o.max_len = None;
                    o.bar = None;
                }
                Cat::Bar => {
                    o.reverse = false;
                    o.not_percent = false;
                }
                _ => o = Default::default(),
            }
            CondLook { opts: o, ..Default::default() }
        };
        let new = CondRule { range: d.range, kind, look };
        match d.parent.take() {
            Some(p) => {
                let (mut m, mut meds) = *p;
                match d.idx {
                    Some(i) if i < m.rules.len() => m.rules[i] = new,
                    _ => {
                        m.rules.push(new);
                        m.sel = m.rules.len() - 1;
                    }
                }
                m.sync_range(&mut meds);
                self.form = Some(Form { eds: meds, focus: 0, data: FormData::CfManager(m) });
            }
            None => {
                self.commit();
                self.checkpoint();
                let rules = &mut self.book.sheets[self.active].cond;
                match d.idx {
                    Some(i) if i < rules.len() => rules[i] = new,
                    _ => rules.push(new),
                }
                self.dirty = true;
                self.status = ui::t!("cf_rule_set").into();
            }
        }
    }

    /// Cancel of the editor: the manager comes back as it was.
    pub(crate) fn cf_edit_cancel(&mut self, d: CfEdit) {
        if let Some(p) = d.parent {
            let (m, mut eds) = *p;
            m.sync_range(&mut eds);
            self.form = Some(Form { eds, focus: 0, data: FormData::CfManager(m) });
        }
    }

    /// "More colors" of a palette in the rule window: the colour window opens over it and gives
    /// the window back with the colour.
    fn cf_more_colour(&mut self, which: u8) {
        let Some(f) = self.form.take() else { return };
        let cur = match &f.data {
            FormData::CfEdit(d) => d.colour_of(which),
            _ => None,
        };
        self.open_color_dlg("cf-colour", cur);
        if let Some(Form { data: FormData::Color(c), .. }) = self.form.as_mut() {
            c.back = Some(Box::new((f, which)));
        }
    }

    pub(crate) fn cf_edit_view(&self, d: &CfEdit, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let cat = d.cat();
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        // A combo box with its list under it
        let dd = |id: &'static str, which: u8, text: SharedString, slot: usize, w: f32, items: Vec<(String, String)>, sel: usize, enabled: bool, cx: &mut Context<Self>| -> AnyElement {
            let mut wrap = div().relative().w(px(us * w)).flex_none()
                .child(ui::controls::combo(id, text, focus == slot, enabled, &ch, us, cx, move |this, _| {
                    if let Some((d, f, _)) = cfe(this) {
                        *f = slot;
                        d.menu = if d.menu == which { 0 } else { which };
                    }
                }));
            if d.menu == which && enabled {
                let list = ui::picklist::panel(&look, None, None, None, &items, sel, |_| ui::picklist::Deco::default(), cx,
                    move |this: &mut Calc, key, _| {
                        if let Some((d, _, eds)) = cfe(this) {
                            d.pick(which, key, eds);
                        }
                    });
                wrap = wrap.child(gpui::deferred(div().absolute().top(px(us * 23.0)).left(px(0.0)).w(px(us * w)).child(list)).with_priority(2));
            }
            wrap.into_any_element()
        };
        let field = |id: &'static str, slot: usize, ed: usize, w: f32, enabled: bool, cx: &mut Context<Self>| {
            div().id(id).w(px(us * w)).flex_none()
                .child(ui::controls::field(if enabled { with_caret(&f.eds[ed], focus == slot) } else { String::new() }, focus == slot && enabled, enabled, &ch, us))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some((d, f, _)) = cfe(this) {
                        *f = slot;
                        d.menu = 0;
                    }
                    cx.notify();
                }))
        };
        // A box for a value or a formula: the range picker mark at its right, as in Euro-Office
        let pick_icon = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg, RANGE_PICK_SVG.as_bytes().to_vec()));
        let pfield = |id: &'static str, slot: usize, ed: usize, w: f32, cx: &mut Context<Self>| {
            div().id(id).w(px(us * w)).flex_none()
                .child(ui::controls::field(with_caret(&f.eds[ed], focus == slot), focus == slot, true, &ch, us)
                    .child(gpui::img(pick_icon.clone()).w(px(us * 14.0)).h(px(us * 14.0)).flex_none()))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some((d, f, _)) = cfe(this) {
                        *f = slot;
                        d.menu = 0;
                    }
                    cx.notify();
                }))
        };
        // The palette under a colour button
        let pal = |which: u8, top: Option<(SharedString, Option<String>)>, cx: &mut Context<Self>| -> AnyElement {
            let spec = ui::palette::Spec {
                top,
                theme: &self.book.theme,
                recent: &self.recent_colors,
                selected: None,
                extra: &[],
                labels: ui::palette::Labels {
                    theme: ui::t!("pal_theme_colours").into(),
                    standard: ui::t!("pal_standard_colours").into(),
                    recent: ui::t!("pal_recent_colours").into(),
                    more: ui::t!("pal_more_colours").into(),
                },
            };
            let p = ui::palette::palette("cfe-pal", &spec, &ch, us, cx, move |this: &mut Calc, pick, _| {
                if let Some((d, _, _)) = cfe(this) {
                    d.menu = 0;
                    match pick {
                        ui::palette::Pick::Top => d.set_colour(which, None),
                        ui::palette::Pick::Color(ref h) => d.set_colour(which, Some(h.clone())),
                        _ => {}
                    }
                }
                if matches!(pick, ui::palette::Pick::More) {
                    this.cf_more_colour(which);
                }
            });
            gpui::deferred(div().absolute().top(px(us * 26.0)).left(px(0.0)).child(p)).with_priority(2).into_any_element()
        };
        let toggle = |id: &'static str, icon: &'static str, slot: usize, on: bool, cx: &mut Context<Self>| {
            ui::ribbonw::small_button(id, Some(icon), None, false, ui::ribbonw::State { on, disabled: false }, &ch, us, cx,
                move |this: &mut Calc, _| {
                    if let Some((d, f, _)) = cfe(this) {
                        *f = slot;
                        d.menu = 0;
                        match slot {
                            E_BOLD => d.look.bold = Some(!d.look.bold.unwrap_or(false)),
                            E_ITALIC => d.look.italic = Some(!d.look.italic.unwrap_or(false)),
                            E_UNDER => d.look.underline = Some(!d.look.underline.unwrap_or(false)),
                            _ => d.look.strike = Some(!d.look.strike.unwrap_or(false)),
                        }
                    }
                })
        };
        // Font and fill colour: the icon applies the last colour, the arrow opens the palette
        let split = |id: &'static str, icon: &'static str, which: u8, slot: usize, cx: &mut Context<Self>| -> gpui::Div {
            let cur = d.colour_of(which);
            let bar = cur.as_deref().and_then(|h| u32::from_str_radix(h, 16).ok()).map(gpui::rgb).unwrap_or(gpui::rgba(0));
            let fallback = if which == 4 { self.last_font_color.clone().unwrap_or_else(|| "000000".into()) }
                else { self.last_fill_color.clone().unwrap_or_else(|| "FFFF00".into()) };
            let b = ui::ribbonw::split_button_bar(id, icon, Some(bar), ui::ribbonw::State::default(), &ch, us, cx,
                move |this: &mut Calc, _| {
                    if let Some((d, f, _)) = cfe(this) {
                        *f = slot;
                        d.menu = 0;
                        let now = d.colour_of(which).unwrap_or_else(|| fallback.clone());
                        d.set_colour(which, Some(now));
                    }
                },
                move |this: &mut Calc, _| {
                    if let Some((d, f, _)) = cfe(this) {
                        *f = slot;
                        d.menu = if d.menu == which { 0 } else { which };
                    }
                });
            let mut w = div().relative().flex_none().child(b);
            if d.menu == which {
                let top = if which == 4 { (ui::t!("automatic").into(), Some("000000".to_string())) } else { (ui::t!("pal_no_fill").into(), None) };
                w = w.child(pal(which, Some(top), cx));
            }
            w
        };
        // The square colour button of a point of a scale
        let swatch_btn = |id: &'static str, which: u8, slot: usize, cx: &mut Context<Self>| -> gpui::Div {
            let hex = d.colours[(which - 6) as usize].clone();
            let b = div().id(id).w(px(us * 44.0)).h(px(us * 22.0)).flex_none().flex().flex_row().items_center().justify_center().gap(px(us * 4.0))
                .rounded(px(3.0)).border_1().cursor_pointer()
                .border_color(if focus == slot { ch.input_focus } else { ch.control_border })
                .child(div().w(px(us * 22.0)).h(px(us * 14.0)).border_1().border_color(ch.control_border).bg(hexc(&hex)))
                .child(ui::glyph::glyph(ui::glyph::Glyph::ChevronDown, us * 10.0, ch.icon))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some((d, f, _)) = cfe(this) {
                        *f = slot;
                        d.menu = if d.menu == which { 0 } else { which };
                    }
                    cx.notify();
                }));
            let mut w = div().relative().flex_none().child(b);
            if d.menu == which {
                w = w.child(pal(which, None, cx));
            }
            w
        };
        let solid = d.look.opts.bar.as_ref().is_some_and(|b| b.solid);
        let label = |t: &'static str| div().h(px(us * 16.0)).flex().items_center().text_size(px(us * 11.0)).text_color(ch.text).child(t);

        let rules = cat.rules();
        let rule_items: Vec<(String, String)> = rules.iter().enumerate().map(|(i, r)| (i.to_string(), r.to_string())).collect();
        let mut body = div().px(px(us * 10.0)).pt(px(us * 8.0)).pb(px(us * 14.0)).min_h(px(us * 283.0)).flex().flex_col()
            .child(header(&ch, us, ui::t!("cf_rule")))
            .child(div().mt(px(us * 4.0)).child(dd("cfe-cat", 1, cat.label().into(), E_CAT, 150.0,
                CATS.iter().enumerate().map(|(i, c)| (i.to_string(), c.label().to_string())).collect(), d.cat, true, cx)));
        // The condition
        let mut cond = div().mt(px(us * 10.0)).flex().flex_row().gap(px(us * 10.0)).items_center();
        if !rules.is_empty() {
            cond = cond.child(dd("cfe-rule", 2, rules.get(d.rule).copied().unwrap_or("").into(), E_RULE, 150.0, rule_items, d.rule, true, cx));
        }
        match cat {
            Cat::Value => {
                cond = cond.child(pfield("cfe-r1", E_R1, 0, 150.0, cx));
                if d.rule >= 6 {
                    cond = cond.child(pfield("cfe-r2", E_R2, 1, 150.0, cx));
                }
            }
            Cat::TopBottom => {
                let spin = ui::controls::spinner("cfe-rank", with_caret(&f.eds[0], focus == E_R1), focus == E_R1, &ch, us, cx, move |this: &mut Calc, up, _| {
                    if let Some((d, f, eds)) = cfe(this) {
                        *f = E_R1;
                        d.menu = 0;
                        let n = eds[0].text().trim().parse::<i64>().unwrap_or(10) + if up { 1 } else { -1 };
                        eds[0] = Editor::new(&n.max(1).to_string());
                    }
                });
                cond = cond.child(div().w(px(us * 100.0)).flex_none().child(spin))
                    .child(dd("cfe-pct", 3, if d.percent { ui::t!("fc_percent") } else { ui::t!("fc_items") }.into(), E_PCT, 100.0,
                        vec![("0".into(), ui::t!("fc_items").to_string()), ("1".into(), ui::t!("fc_percent").to_string())], d.percent as usize, true, cx));
            }
            Cat::Text => cond = cond.child(field("cfe-r1", E_R1, 0, 150.0, true, cx)),
            Cat::Formula => cond = cond.child(pfield("cfe-r1", E_R1, 0, 310.0, cx)),
            _ => {}
        }
        body = body.child(cond);
        if cat.has_format() {
            let l = &d.look;
            body = body.child(div().mt(px(us * 14.0)).child(header(&ch, us, ui::t!("cf_format"))))
                .child(div().mt(px(us * 4.0)).child(self.cf_preset_combo(d, focus, &ch, us, &look, cx)))
                .child(div().mt(px(us * 10.0)).flex().flex_row().gap(px(us * 3.0)).items_center()
                    .child(toggle("cfe-b", "bold", E_BOLD, l.bold == Some(true), cx))
                    .child(toggle("cfe-i", "italic", E_ITALIC, l.italic == Some(true), cx))
                    .child(toggle("cfe-u", "underline", E_UNDER, l.underline == Some(true), cx))
                    .child(toggle("cfe-s", "strikeout", E_STRIKE, l.strike == Some(true), cx))
                    .child(split("cfe-font", "fontcolor", 4, E_FONT, cx))
                    .child(split("cfe-fill", "fillparag", 5, E_FILL, cx))
                    .child(div().w(px(us * 7.0)))
                    .child(crate::dlg::plain(&ch, us, "cfe-clear", ui::t!("cfe_clear")).px(px(us * 12.0))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some((d, f, _)) = cfe(this) {
                                *f = E_CLEAR;
                                d.menu = 0;
                                d.look = CondLook::default();
                            }
                            cx.notify();
                        }))))
                .child(div().mt(px(us * 14.0)).child(header(&ch, us, ui::t!("cf_preview"))))
                .child({
                    let none = l.is_empty();
                    let mut p = div().mt(px(us * 4.0)).h(px(us * 40.0)).w(px(us * 150.0)).flex().items_center().justify_center()
                        .border_1().border_color(ch.control_border).text_size(px(us * 14.0))
                        // A cell: white with black text unless the rule says otherwise, in both themes
                        .text_color(l.color.as_deref().map(hexc).unwrap_or(gpui::black().into()))
                        .bg(l.fill.as_deref().map(hexc).unwrap_or(gpui::white().into()));
                    if l.bold == Some(true) { p = p.font_weight(gpui::FontWeight::BOLD) }
                    if l.italic == Some(true) { p = p.italic() }
                    if l.underline == Some(true) { p = p.underline() }
                    if l.strike == Some(true) { p = p.line_through() }
                    p.child(if none { ui::t!("cfe_no_format") } else { ui::t!("cfe_example") })
                });
        } else if matches!(cat, Cat::Scale2 | Cat::Scale3 | Cat::Bar) {
            // The points: a column for each, with its type, its value and (for a scale) its colour
            let titles = [
                if cat == Cat::Bar { ui::t!("cfe_minimum") } else { ui::t!("cfe_minpoint") },
                ui::t!("cfe_midpoint"),
                if cat == Cat::Bar { ui::t!("cfe_maximum") } else { ui::t!("cfe_maxpoint") },
            ];
            let mut cols = div().mt(px(us * 14.0)).flex().flex_row().gap(px(us * 10.0)).items_start();
            for i in d.points() {
                let kinds = vo_kinds(i);
                let sel = kinds.iter().position(|k| *k == d.vos[i].kind).unwrap_or(0);
                let items: Vec<(String, String)> = kinds.iter().enumerate().map(|(n, k)| (n.to_string(), vo_name(*k).to_string())).collect();
                let has_val = !matches!(d.vos[i].kind, CondVoKind::Min | CondVoKind::Max);
                let which = 11 + i as u8;
                let mut col = div().w(px(us * 150.0)).flex_none().flex().flex_col().gap(px(us * 6.0))
                    .child(label(titles[i]))
                    .child(dd(["cfe-t0", "cfe-t1", "cfe-t2"][i], which, vo_name(d.vos[i].kind).into(), [E_T0, E_T1, E_T2][i], 150.0, items, sel, true, cx))
                    .child(field(["cfe-v0", "cfe-v1", "cfe-v2"][i], [E_V0, E_V1, E_V2][i], [2usize, 3, 4][i], 150.0, has_val, cx));
                if cat != Cat::Bar {
                    col = col.child(swatch_btn(["cfe-c1", "cfe-c2", "cfe-c3"][i], 6 + i as u8, [E_C1, E_C2, E_C3][i], cx));
                }
                cols = cols.child(col);
            }
            body = body.child(cols);
            if cat == Cat::Bar {
                body = body.child(div().mt(px(us * 14.0)).child(header(&ch, us, ui::t!("cfe_appearance"))))
                    .child(div().mt(px(us * 6.0)).flex().flex_row().items_center().gap(px(us * 10.0))
                        .child(label(ui::t!("cfe_fill_colour")))
                        .child(dd("cfe-bfill", 14, if solid { ui::t!("cfe_bar_solid") } else { ui::t!("cfe_bar_gradient") }.into(), E_BFILL, 100.0,
                            vec![("0".into(), ui::t!("cfe_bar_gradient").to_string()), ("1".into(), ui::t!("cfe_bar_solid").to_string())], solid as usize, true, cx))
                        .child(swatch_btn("cfe-c1", 6, E_C1, cx)))
                    .child(div().mt(px(us * 8.0)).child(ui::ribbonw::check_box("cfe-bonly", ui::t!("cfe_bar_only"), d.look.opts.hide_value, false, &ch, us, cx,
                        move |this: &mut Calc, on, _| {
                            if let Some((d, f, _)) = cfe(this) {
                                *f = E_BONLY;
                                d.menu = 0;
                                d.look.opts.hide_value = on;
                            }
                        })));
            }
            // A strip that shows the scale, or a bar of the colour
            let strip = if cat == Cat::Bar {
                div().h(px(us * 20.0)).w(px(us * 150.0)).rounded(px(2.0)).border_1().border_color(ch.control_border)
                    .child(div().h_full().w(px(us * 100.0)).bg(hexc(&d.colours[0])))
            } else {
                div().h(px(us * 20.0)).w_full().flex().flex_row().rounded(px(2.0)).overflow_hidden()
                    .children((0..24).map(|i| {
                        let t = i as f32 / 23.0;
                        div().flex_1().h_full().bg(scale_colour(&d.colours, cat == Cat::Scale3, t))
                    }))
            };
            body = body.child(div().mt(px(us * 14.0)).child(header(&ch, us, ui::t!("cf_preview")))).child(div().mt(px(us * 4.0)).child(strip));
        } else if cat == Cat::Icons {
            // Euro-Office's rows: the style, the two check boxes, then a row for each icon from
            // the highest down, with its condition (FormatRulesEditDlg.js)
            let name = ICON_SETS[d.icons.min(ICON_SETS.len() - 1)];
            body = body.child(div().mt(px(us * 14.0)).child(header(&ch, us, ui::t!("cfe_icon_style"))));
            let chk = |id: &'static str, text: &str, on: bool, slot: usize, cx: &mut Context<Self>| {
                ui::ribbonw::check_box(id, text, on, false, &ch, us, cx, move |this: &mut Calc, on, _| {
                    if let Some((d, f, _)) = cfe(this) {
                        *f = slot;
                        d.menu = 0;
                        if slot == E_REV { d.look.opts.reverse = on } else { d.look.opts.hide_value = on }
                    }
                })
            };
            // The style, "show icon only" and the order in one row, as Euro-Office's
            body = body.child(div().mt(px(us * 6.0)).flex().flex_row().items_center().gap(px(us * 20.0))
                .child(dd("cfe-icons", 9, name.into(), E_C1, 120.0,
                    ICON_SETS.iter().enumerate().map(|(i, s)| (i.to_string(), s.to_string())).collect(), d.icons, true, cx))
                .child(chk("cfe-only", ui::t!("cfe_icon_only"), d.look.opts.hide_value, E_ONLY, cx))
                .child(chk("cfe-rev", ui::t!("cfe_icon_reverse"), d.look.opts.reverse, E_REV, cx)));
            let k = d.icon_pts.len().clamp(2, 5);
            let val_of = |i: usize| -> String {
                let v = f.eds[[0usize, 1, 2, 3][i - 1]].text().trim().to_string();
                if d.icon_pts[i].kind != CondVoKind::Formula && v.replace(',', "").parse::<f64>().is_ok() { v } else { ui::t!("cfe_formula").to_string() }
            };
            let prev_op = |i: usize| if d.icon_pts[i].gte { "<" } else { "<=" };
            let mut rows = div().mt(px(us * 12.0)).flex().flex_col().gap(px(us * 8.0));
            for i in (0..k).rev() {
                // The highest icon is the one of the last point; a reversed set swaps the glyphs
                let t = if d.look.opts.reverse { 1.0 - i as f64 / (k - 1) as f64 } else { i as f64 / (k - 1) as f64 };
                let (glyph, gc) = typeset::look::icon_of(name, t);
                let text = if i == k - 1 {
                    ui::t!("cfe_icon_when_last").to_string()
                } else if i == 0 {
                    ui::tf!("cfe_icon_when_first", prev_op(1), val_of(1)).to_string()
                } else {
                    ui::tf!("cfe_icon_when", prev_op(i + 1), val_of(i + 1)).to_string()
                };
                let mut row = div().flex().flex_row().items_center().gap(px(us * 8.0))
                    .child(div().w(px(us * 18.0)).flex_none().child(ui::menu::icon_poly(glyph, u32::from_str_radix(gc, 16).unwrap_or(0), us * 16.0)))
                    .child(div().w(px(us * 150.0)).flex_none().text_size(px(us * 11.0)).text_color(ch.text).child(SharedString::from(text)));
                if i > 0 {
                    let v = &d.icon_pts[i];
                    let sel = ICON_VO_KINDS.iter().position(|x| *x == v.kind).unwrap_or(0);
                    row = row
                        .child(dd(["cfe-o1", "cfe-o2", "cfe-o3", "cfe-o4"][i - 1], 20 + i as u8, if v.gte { ">=" } else { ">" }.into(), E_O1 + i - 1, 56.0,
                            vec![("0".into(), ">=".into()), ("1".into(), ">".into())], !v.gte as usize, true, cx))
                        .child(field(["cfe-p1", "cfe-p2", "cfe-p3", "cfe-p4"][i - 1], [E_R1, E_R2, E_V0, E_V1][i - 1], i - 1, 70.0, true, cx))
                        .child(dd(["cfe-y1", "cfe-y2", "cfe-y3", "cfe-y4"][i - 1], 30 + i as u8, vo_name(v.kind).into(), E_I1 + i - 1, 100.0,
                            ICON_VO_KINDS.iter().enumerate().map(|(n, x)| (n.to_string(), vo_name(*x).to_string())).collect(), sel, true, cx));
                }
                rows = rows.child(row);
            }
            body = body.child(rows);
        }
        if let Some(w) = &d.warn {
            body = body.child(div().mt(px(us * 8.0)).text_size(px(us * 11.0)).text_color(ch.primary).child(SharedString::from(w.clone())));
        }
        crate::form::dialog(&ch, us, 491.0, if d.idx.is_some() { ui::t!("cf_title_edit") } else { ui::t!("cf_title_new") }, cx, body, None)
    }

    /// The Presets combo box of the format row: its caption is "Presets" and its list shows
    /// the examples as they look.
    fn cf_preset_combo(&self, d: &CfEdit, focus: usize, ch: &Chrome, us: f32, _look: &ui::picklist::Look, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let mut wrap = div().relative().w(px(us * 150.0)).flex_none()
            .child(ui::controls::combo("cfe-preset", ui::t!("cfe_presets"), focus == E_PRESET, true, &ch, us, cx, move |this, _| {
                if let Some((d, f, _)) = cfe(this) {
                    *f = E_PRESET;
                    d.menu = if d.menu == 10 { 0 } else { 10 };
                }
            }));
        if d.menu == 10 {
            let mut list = div().w(px(us * 150.0)).bg(ch.toolbar).border_1().border_color(ch.border).rounded(px(4.0)).shadow_md().py(px(us * 4.0)).flex().flex_col()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
            for (i, (c, f)) in PRESETS.iter().enumerate() {
                list = list.child(div().px(px(us * 10.0)).py(px(us * 3.0)).child(
                    div().id(SharedString::from(format!("cfe-pre{i}"))).h(px(us * 22.0)).flex().items_center().justify_center().cursor_pointer()
                        .text_size(px(us * 12.0))
                        .bg(f.map(hexc).unwrap_or(gpui::rgb(0xFFFFFF)))
                        .text_color(c.map(hexc).unwrap_or(gpui::rgba(0)))
                        .child(if c.is_some() { ui::t!("cfe_example") } else { "" })
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some((d, _, eds)) = cfe(this) {
                                d.pick(10, &i.to_string(), eds);
                            }
                            cx.notify();
                        }))));
            }
            wrap = wrap.child(gpui::deferred(div().absolute().top(px(us * 23.0)).left(px(0.0)).child(list)).with_priority(2));
        }
        wrap.into_any_element()
    }
}

fn hexc(h: &str) -> gpui::Rgba {
    let v = u32::from_str_radix(h.trim_start_matches('#'), 16).unwrap_or(0);
    gpui::rgb(v)
}

fn scale_colour(c: &[String; 3], three: bool, t: f32) -> gpui::Rgba {
    let (a, m, b) = (hexc(&c[0]), hexc(&c[1]), hexc(&c[2]));
    let mix = |x: gpui::Rgba, y: gpui::Rgba, t: f32| gpui::Rgba {
        r: x.r + (y.r - x.r) * t, g: x.g + (y.g - x.g) * t, b: x.b + (y.b - x.b) * t, a: 1.0,
    };
    if three {
        if t < 0.5 { mix(a, m, t * 2.0) } else { mix(m, b, (t - 0.5) * 2.0) }
    } else {
        mix(a, b, t)
    }
}

// ---- the manager ----

pub(crate) struct CfManager {
    /// A copy of the sheet's rules; OK puts it back
    pub(crate) rules: Vec<CondRule>,
    pub(crate) sel: usize,
    pub(crate) top: usize,
    /// Show the rules of the selection only (false: of the whole sheet)
    pub(crate) selection_only: bool,
    pub(crate) selection: (Pos, Pos),
    pub(crate) menu: u8,
    /// The "Apply to" box of the chosen rule has been pressed and takes the keys; until then it
    /// is plain text with the range picker mark, as in Euro-Office
    pub(crate) range_edit: bool,
}

/// The range picker mark at the right of the "Apply to" box (a dashed square with a small cross)
pub(crate) const RANGE_PICK_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 14 14"><rect x="1.5" y="1.5" width="9" height="9" fill="none" stroke="#444" stroke-width="1" stroke-dasharray="2 1.5"/><path d="M10.5 8v5M8 10.5h5" stroke="#444" stroke-width="1.2"/></svg>"##;

/// Rows that fit the list (Euro-Office's list is 201 px high: 25 px header, 32 px rows).
const M_ROWS: usize = 5;

/// A range as the manager shows it: `=$C$3:$C$14`, as Euro-Office's.
fn range_text(r: (Pos, Pos)) -> String {
    let a = |p: Pos| {
        let t = p.a1();
        let at = t.find(|c: char| c.is_ascii_digit()).unwrap_or(t.len());
        format!("${}${}", &t[..at], &t[at..])
    };
    format!("={}:{}", a(r.0), a(r.1))
}

impl CfManager {
    pub(crate) fn step(&mut self, down: bool) {
        let shown = self.shown();
        let Some(at) = shown.iter().position(|i| *i == self.sel) else {
            if let Some(f) = shown.first() { self.sel = *f }
            return;
        };
        let to = if down { (at + 1).min(shown.len() - 1) } else { at.saturating_sub(1) };
        self.sel = shown[to];
        if to < self.top { self.top = to } else if to >= self.top + M_ROWS { self.top = to + 1 - M_ROWS }
    }

    /// Puts the range of the chosen rule into the "Apply to" field.
    pub(crate) fn sync_range(&self, eds: &mut [Editor]) {
        let t = self.rules.get(self.sel).map(|r| range_text(r.range)).unwrap_or_default();
        if let Some(e) = eds.first_mut() {
            *e = Editor::new(&t);
            let n = t.len();
            e.move_to(n, false);
        }
    }

    /// The "Apply to" field was typed in: the chosen rule takes the range when it reads.
    pub(crate) fn range_edited(&mut self, text: &str) {
        let t = text.trim().trim_start_matches('=').replace('$', "");
        let (a, b) = t.split_once(':').unwrap_or((&t, &t));
        if let (Some(a), Some(b), Some(r)) = (Pos::parse(a.trim()), Pos::parse(b.trim()), self.rules.get_mut(self.sel)) {
            r.range = (Pos::new(a.row.min(b.row), a.col.min(b.col)), Pos::new(a.row.max(b.row), a.col.max(b.col)));
        }
    }

    /// Indexes of the rules the list shows.
    fn shown(&self) -> Vec<usize> {
        let (a, b) = self.selection;
        (0..self.rules.len())
            .filter(|i| {
                !self.selection_only || {
                    let (c, d) = self.rules[*i].range;
                    c.row <= b.row && a.row <= d.row && c.col <= b.col && a.col <= d.col
                }
            })
            .collect()
    }
}

impl Calc {
    pub(crate) fn open_cf_manager(&mut self) {
        self.commit();
        let sel = self.sel_rect();
        let rules = self.book.sheets[self.active].cond.clone();
        let mut m = CfManager { rules, sel: 0, top: 0, selection_only: true, selection: sel, menu: 0, range_edit: false };
        if let Some(f) = m.shown().first() {
            m.sel = *f;
        }
        self.close_menus();
        let mut eds = vec![Editor::new("")];
        m.sync_range(&mut eds);
        self.form = Some(Form { eds, focus: 0, data: FormData::CfManager(m) });
    }

    pub(crate) fn cf_manager_ok(&mut self, m: CfManager) {
        self.checkpoint();
        self.book.sheets[self.active].cond = m.rules;
        self.dirty = true;
        recalc_book(&mut self.book, self.active);
        self.status = ui::t!("cf_rules_saved").into();
    }

    /// New, Edit, Delete, Up and Down of the manager.
    pub(crate) fn cf_manager_act(&mut self, act: u8) {
        let Some(Form { data: FormData::CfManager(m), eds, .. }) = self.form.as_mut() else { return };
        match act {
            0 | 1 => {
                // New (0) and Edit (1) open the editor over the manager
                if act == 1 && m.sel >= m.rules.len() {
                    return;
                }
                let idx = if act == 1 { Some(m.sel) } else { None };
                let Some(Form { eds, data: FormData::CfManager(m), .. }) = self.form.take() else { return };
                self.open_cf_edit(idx, Some(Box::new((m, eds))));
            }
            2 => {
                if m.sel < m.rules.len() {
                    m.rules.remove(m.sel);
                    m.sel = m.sel.min(m.rules.len().saturating_sub(1));
                }
                m.sync_range(eds);
            }
            3 => {
                if m.sel > 0 && m.sel < m.rules.len() {
                    m.rules.swap(m.sel, m.sel - 1);
                    m.sel -= 1;
                }
                m.sync_range(eds);
            }
            _ => {
                if m.sel + 1 < m.rules.len() {
                    m.rules.swap(m.sel, m.sel + 1);
                    m.sel += 1;
                }
                m.sync_range(eds);
            }
        }
    }

    pub(crate) fn cf_manager_view(&self, m: &CfManager, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let scope: SharedString = if m.selection_only { ui::t!("cf_selection") } else { ui::t!("cf_sheet") }.into();
        let shown = m.shown();
        let at = shown.iter().position(|i| *i == m.sel);
        let has = at.is_some();
        // New, Edit, Delete (text) and the two arrows (chevrons); a button that cannot act is dimmed
        let btn = |id: &'static str, label: Option<&'static str>, up: Option<bool>, act: u8, on: bool, cx: &mut Context<Self>| {
            let mut b = crate::dlg::plain(&ch, us, id, "").min_w(px(us * 28.0)).px(px(us * 8.0))
                .font_weight(gpui::FontWeight::NORMAL);
            b = match (label, up) {
                (Some(t), _) => b.child(t),
                (None, Some(u)) => b.child(ui::glyph::glyph(if u { ui::glyph::Glyph::ChevronUp } else { ui::glyph::Glyph::ChevronDown }, us * 10.0, ch.icon)),
                _ => b,
            };
            if !on {
                return b.opacity(ch.disabled_opacity);
            }
            b.on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.cf_manager_act(act);
                cx.notify();
            }))
        };
        let mut list = div().id("cfm-list").w_full().h(px(us * 201.0)).flex().flex_col().overflow_hidden()
            .border_1().border_color(ch.control_border).rounded(px(4.0)).bg(ch.toolbar)
            .child(div().h(px(us * 25.0)).flex_none().flex().flex_row().items_center().px(px(us * 8.0))
                .border_b_1().border_color(ch.divider).text_size(px(us * 11.0)).text_color(ch.text3)
                .child(div().w(px(us * 198.0)).child(ui::t!("cf_rules")))
                .child(div().w(px(us * 196.0)).child(ui::t!("cf_apply")))
                .child(div().flex_1().child(ui::t!("cf_format"))));
        for (_n, i) in shown.iter().enumerate().skip(m.top).take(M_ROWS + 1) {
            let i = *i;
            let r = &m.rules[i];
            let on = i == m.sel;
            // The preview: the look of the rule, or what a bar or a scale draws
            let prev = match r.kind.visual() {
                Some(CondKind::Scale(a, mid, b)) => {
                    let cols = [a.clone(), mid.clone().unwrap_or_else(|| a.clone()), b.clone()];
                    div().w(px(us * 110.0)).h(px(us * 20.0)).flex().flex_row().border_1().border_color(ch.control_border)
                        .children((0..16).map(|k| div().flex_1().h_full().bg(scale_colour(&cols, mid.is_some(), k as f32 / 15.0))))
                }
                Some(CondKind::Bar(c)) => div().w(px(us * 110.0)).h(px(us * 20.0)).border_1().border_color(ch.control_border)
                    .child(div().h_full().w(px(us * 70.0)).bg(hexc(c))),
                Some(_) => div().w(px(us * 110.0)).h(px(us * 20.0)),
                None => {
                    let mut p = div().w(px(us * 110.0)).h(px(us * 20.0)).flex().items_center().justify_center()
                        .border_1().border_color(ch.control_border).text_size(px(us * 11.0))
                        .bg(r.look.fill.as_deref().map(hexc).unwrap_or(gpui::white().into()))
                        .text_color(r.look.color.as_deref().map(hexc).unwrap_or(gpui::black().into()));
                    if r.look.bold == Some(true) { p = p.font_weight(gpui::FontWeight::BOLD) }
                    if r.look.italic == Some(true) { p = p.italic() }
                    if r.look.underline == Some(true) { p = p.underline() }
                    if r.look.strike == Some(true) { p = p.line_through() }
                    p.child(ui::t!("cfe_example"))
                }
            };
            // "Apply to" of the chosen rule is a field that takes the keys
            let apply: AnyElement = if on && m.range_edit {
                div().w(px(us * 180.0)).child(ui::controls::field(with_caret(&f.eds[0], true), true, true, &ch, us)).into_any_element()
            } else if on {
                let icon = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg, RANGE_PICK_SVG.as_bytes().to_vec()));
                div().id(SharedString::from(format!("cfm-a{i}"))).w(px(us * 180.0)).cursor_text()
                    .child(ui::controls::field(range_text(r.range), false, true, &ch, us)
                        .child(gpui::img(icon).w(px(us * 14.0)).h(px(us * 14.0)).flex_none()))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(Form { data: FormData::CfManager(m), eds, .. }) = this.form.as_mut() {
                            m.sel = i;
                            m.menu = 0;
                            m.range_edit = true;
                            m.sync_range(eds);
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                div().w(px(us * 180.0)).child(ui::controls::field(range_text(r.range), false, true, &ch, us)).into_any_element()
            };
            list = list.child(
                div().id(SharedString::from(format!("cfm-r{i}"))).h(px(us * 32.0)).flex_none().flex().flex_row().items_center().px(px(us * 8.0))
                    .text_size(px(us * 11.0)).cursor_pointer().border_b_1().border_color(ch.divider)
                    .when(on, |d| d.bg(ch.pressed))
                    .child(div().w(px(us * 198.0)).pr(px(us * 10.0)).whitespace_nowrap().overflow_hidden().child(SharedString::from(cond_kind_name(&r.kind))))
                    .child(div().w(px(us * 196.0)).child(apply))
                    .child(prev)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if let Some(Form { data: FormData::CfManager(m), eds, .. }) = this.form.as_mut() {
                            m.sel = i;
                            m.menu = 0;
                            m.range_edit = false;
                            m.sync_range(eds);
                        }
                        if e.click_count >= 2 {
                            this.cf_manager_act(1);
                        }
                        cx.notify();
                    })),
            );
        }
        let body = div().px(px(us * 16.0)).pt(px(us * 6.0)).pb(px(us * 13.0)).flex().flex_col().gap(px(us * 8.0))
            .child(div().text_size(px(us * 11.0)).child(ui::t!("cf_scope")))
            .child(div().flex().flex_row().gap(px(us * 6.0)).items_center()
                .child(div().w(px(us * 185.0)).child(ui::controls::combo("cfm-scope", scope, m.menu == 1, true, &ch, us, cx, |this, _| {
                    if let Some(Form { data: FormData::CfManager(m), .. }) = this.form.as_mut() {
                        m.menu = if m.menu == 1 { 0 } else { 1 };
                    }
                })))
                .child(div().flex_1())
                .child(btn("cfm-new", Some(ui::t!("cf_new")), None, 0, true, cx))
                .child(btn("cfm-edit", Some(ui::t!("cf_edit")), None, 1, has, cx))
                .child(btn("cfm-up", None, Some(true), 3, at.is_some_and(|a| a > 0), cx))
                .child(btn("cfm-down", None, Some(false), 4, at.is_some_and(|a| a + 1 < shown.len()), cx))
                .child(btn("cfm-del", Some(ui::t!("cf_delete")), None, 2, has, cx)))
            .child(list);
        // The list of scopes under the combo box (36 title, 6 padding, 14 label, 8 gap, 22 box)
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = (m.menu == 1).then(|| {
            let items: Vec<(String, String)> = vec![("1".into(), ui::t!("cf_selection").to_string()), ("0".into(), ui::t!("cf_sheet").to_string())];
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * 16.0, at: us * (crate::dlg::HEAD + 6.0 + 14.0 + 8.0 + 22.0), up: false, max_h: 140.0 * us,
                    width: ui::picklist::Width::Fixed(us * 185.0), grid: None }),
                None, None, &items, if m.selection_only { 0 } else { 1 }, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    if let Some(Form { data: FormData::CfManager(m), eds, .. }) = this.form.as_mut() {
                        m.selection_only = key == "1";
                        m.menu = 0;
                        if let Some(f) = m.shown().first() { m.sel = *f; m.top = 0 }
                        m.sync_range(eds);
                    }
                }).into_any_element()
        });
        crate::form::dialog(&ch, us, 562.0, ui::t!("cf_title"), cx, body, overlay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range() -> (Pos, Pos) {
        (Pos::new(1, 1), Pos::new(9, 1))
    }

    fn cols() -> [String; 3] {
        ["F8696B".into(), "FFEB84".into(), "63BE7B".into()]
    }

    #[test]
    fn native_kinds_go_both_ways() {
        let k = build_kind(Cat::Value, 1, "100", "", false, range(), &cols(), 0).unwrap();
        assert_eq!(k, CondKind::Cmp(CondOp::Ge, 100.0));
        let (c, r, a, _, _, _) = read_kind(&k);
        assert_eq!((c, r, a.as_str()), (Cat::Value, 1, "100"));
        let k = build_kind(Cat::Value, 7, "5", "1", false, range(), &cols(), 0).unwrap();
        assert_eq!(k, CondKind::Between(1.0, 5.0, true));
        assert_eq!(build_kind(Cat::TopBottom, 1, "3", "", false, range(), &cols(), 0).unwrap(), CondKind::Top(3, true));
        assert_eq!(build_kind(Cat::Dup, 1, "", "", false, range(), &cols(), 0).unwrap(), CondKind::Dup(true));
        assert_eq!(build_kind(Cat::Scale2, 0, "", "", false, range(), &cols(), 0).unwrap(), CondKind::Scale("F8696B".into(), None, "63BE7B".into()));
    }

    #[test]
    fn the_rules_have_types_of_their_own() {
        let k = |cat, rule, r1: &str, pct| build_kind(cat, rule, r1, "", pct, range(), &cols(), 0).unwrap();
        assert_eq!(k(Cat::Text, 2, "ab", false), CondKind::More(CondMore::Begins("ab".into())));
        assert_eq!(k(Cat::Blanks, 2, "", false), CondKind::More(CondMore::Errors(true)));
        assert_eq!(k(Cat::Average, 4, "", false), CondKind::More(CondMore::AvgEx { below: false, equal: false, std: 1 }));
        assert_eq!(k(Cat::TopBottom, 1, "20", true), CondKind::More(CondMore::TopPercent(20, true)));
        assert_eq!(k(Cat::Time, 1, "", false), CondKind::More(CondMore::Period(CondPeriod::Today)));
        // And back to the editor
        for (cat, rule, r1, pct) in [(Cat::Text, 3, "x", false), (Cat::Average, 7, "", false), (Cat::Time, 9, "", false), (Cat::Blanks, 1, "", false)] {
            let (c, r, a, _, _, _) = read_kind(&k(cat, rule, r1, pct));
            assert_eq!((c, r, a.as_str()), (cat, rule, r1));
        }
        assert_eq!(k(Cat::Value, 4, "=\"x\"", false), CondKind::Formula("B2=\"x\"".into()));
        assert!(build_kind(Cat::Value, 0, "", "", false, range(), &cols(), 0).is_err());
    }
}

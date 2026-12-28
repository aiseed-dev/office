//! Reading the conditional formats of an ods sheet (LibreOffice's calcext extension)

use quick_xml::events::BytesStart;

use super::*;

/// The conditional format being read, and the rule in it that has points of its own
#[derive(Default)]
pub(super) struct CondReader {
    /// The ranges the format covers
    ranges: Vec<(Pos, Pos)>,
    /// The colours and the points of the colour scale being read
    scale: Vec<String>,
    scale_vo: Vec<Option<book::CondVo>>,
    /// The colour and the points (`calcext:formatting-entry`) of the data bar being read
    bar_now: Option<String>,
    bar_vo: Vec<Option<book::CondVo>>,
    bar_look: book::CondLook,
    /// The name and the points of the icon set being read
    icon_now: Option<String>,
    icon_vo: Vec<Option<book::CondVo>>,
    icon_look: book::CondLook,
}

/// A colour attribute without its `#`
fn hex(e: &BytesStart<'_>, key: &str) -> Option<String> {
    attr(e, key).and_then(|c| c.strip_prefix('#').map(|h| h.to_ascii_uppercase()))
}

/// The point an entry of a colour scale, a data bar or an icon set names
fn point(e: &BytesStart<'_>) -> Option<book::CondVo> {
    let val = attr(e, "calcext:value").unwrap_or_default();
    let kind = match attr(e, "calcext:type").as_deref() {
        Some("minimum") | Some("auto-minimum") => book::CondVoKind::Min,
        Some("maximum") | Some("auto-maximum") => book::CondVoKind::Max,
        Some("number") => book::CondVoKind::Num,
        Some("percent") => book::CondVoKind::Percent,
        Some("percentile") => book::CondVoKind::Percentile,
        Some("formula") => book::CondVoKind::Formula,
        _ => return None,
    };
    Some(book::CondVo {
        val: if matches!(kind, book::CondVoKind::Min | book::CondVoKind::Max) { String::new() } else { val },
        kind,
        gte: true,
    })
}

/// The rule with its points, when every one of them was understood
fn with_points(kind: book::CondKind, vos: &[Option<book::CondVo>]) -> book::CondKind {
    match vos.iter().cloned().collect::<Option<Vec<book::CondVo>>>() {
        Some(v) => kind.with_vos(v),
        None => kind,
    }
}

impl CondReader {
    /// The same rule for each range of the format
    fn push(&self, sh: &mut Sheet, kind: &book::CondKind, look: &book::CondLook) {
        self.push_from(sh, None, kind, look);
    }

    /// The same, with a formula that was written for the cell `base`
    fn push_from(&self, sh: &mut Sheet, base: Option<Pos>, kind: &book::CondKind, look: &book::CondLook) {
        for r in &self.ranges {
            let base = base.unwrap_or(r.0);
            let kind = kind.moved(r.0.row as i64 - base.row as i64, r.0.col as i64 - base.col as i64);
            sh.cond.push(book::CondRule { range: *r, kind, look: look.clone() });
        }
    }

    /// A `calcext:` element begins (`empty`: it has no end tag)
    pub fn start(&mut self, e: &BytesStart<'_>, empty: bool, cells: &CellStyles, sheet: Option<&mut Sheet>, rep: &mut Report) {
        match e.name().as_ref() {
            b"calcext:conditional-format" => {
                self.ranges = attr(e, "calcext:target-range-address").map(|v| super::super::page::print_ranges(&v)).unwrap_or_default();
            }
            b"calcext:condition" => {
                // The references count from the base cell, which need not be the first cell of the range
                let base = attr(e, "calcext:base-cell-address").and_then(|a| super::super::page::print_ranges(&a).first().map(|r| r.0));
                let at = base.or(self.ranges.first().map(|r| r.0)).unwrap_or_default();
                let kind = attr(e, "calcext:value").and_then(|v| super::super::cond::kind_of(&v, at));
                let look = attr(e, "calcext:apply-style-name").map(|n| cells.cond_look(&n)).unwrap_or_default();
                match (kind, sheet) {
                    (Some(kind), Some(sh)) => self.push_from(sh, Some(at), &kind, &look),
                    _ => rep_note(rep, "calcext:condition"),
                }
            }
            b"calcext:data-bar" => self.bar(e, empty, sheet),
            b"calcext:formatting-entry" if self.bar_now.is_some() => self.bar_vo.push(point(e)),
            b"calcext:color-scale" if !empty => {
                self.scale.clear();
                self.scale_vo.clear();
            }
            b"calcext:color-scale-entry" => {
                if let Some(c) = hex(e, "calcext:color") {
                    self.scale.push(c);
                    self.scale_vo.push(point(e));
                }
            }
            b"calcext:icon-set" => {
                let name = attr(e, "calcext:icon-set-type").unwrap_or_else(|| "3Arrows".into());
                self.icon_look = book::CondLook {
                    opts: book::CondOpts { hide_value: attr(e, "calcext:show-value").as_deref() == Some("false"), ..Default::default() },
                    ..Default::default()
                };
                if empty {
                    if let Some(sh) = sheet {
                        self.push(sh, &book::CondKind::Icons(name), &self.icon_look);
                    }
                } else {
                    // The rule is made at the end tag, when its points are known
                    self.icon_now = Some(name);
                    self.icon_vo.clear();
                }
            }
            b"calcext:formatting-entry" if self.icon_now.is_some() => {
                // LibreOffice's export puts the attribute of the icon set on the first entry
                if attr(e, "calcext:show-value").as_deref() == Some("false") {
                    self.icon_look.opts.hide_value = true;
                }
                self.icon_vo.push(point(e));
            }
            b"calcext:date-is" => {
                let per = attr(e, "calcext:date").and_then(|n| super::super::write::date_is_period(&n));
                let look = attr(e, "calcext:style").map(|n| cells.cond_look(&n)).unwrap_or_default();
                match (per, sheet) {
                    (Some(per), Some(sh)) => self.push(sh, &book::CondKind::More(book::CondMore::Period(per)), &look),
                    _ => rep_note(rep, "calcext:date-is"),
                }
            }
            _ => {}
        }
    }

    /// A data bar, with what it holds beside its points: lengths, value shown, gradient, negative
    /// colour and axis
    fn bar(&mut self, e: &BytesStart<'_>, empty: bool, sheet: Option<&mut Sheet>) {
        let color = hex(e, "calcext:positive-color").unwrap_or_else(|| "638EC6".into());
        let ext = book::BarExt {
            solid: attr(e, "calcext:gradient").as_deref() == Some("false"),
            neg_fill: hex(e, "calcext:negative-color").filter(|c| *c != color),
            neg_same_fill: hex(e, "calcext:negative-color").is_none_or(|c| c == color),
            axis: Some(match attr(e, "calcext:axis-position").as_deref() {
                Some("none") => "none",
                Some("middle") => "middle",
                _ => "automatic",
            }.to_string()),
            axis_color: hex(e, "calcext:axis-color"),
            ..Default::default()
        };
        self.bar_look = book::CondLook {
            opts: book::CondOpts {
                hide_value: attr(e, "calcext:show-value").as_deref() == Some("false"),
                min_len: attr(e, "calcext:min-length").and_then(|v| v.parse().ok()),
                max_len: attr(e, "calcext:max-length").and_then(|v| v.parse().ok()),
                bar: Some(Box::new(ext)),
                ..Default::default()
            },
            ..Default::default()
        };
        if empty {
            if let Some(sh) = sheet {
                self.push(sh, &book::CondKind::Bar(color), &self.bar_look);
            }
        } else {
            // The rule is made at the end tag, when its points are known
            self.bar_now = Some(color);
            self.bar_vo.clear();
        }
    }

    /// A `calcext:` element ends
    pub fn end(&mut self, name: &[u8], sheet: Option<&mut Sheet>, rep: &mut Report) {
        match name {
            b"calcext:data-bar" => {
                if let (Some(color), Some(sh)) = (self.bar_now.take(), sheet) {
                    self.push(sh, &with_points(book::CondKind::Bar(color), &self.bar_vo), &self.bar_look);
                }
            }
            b"calcext:icon-set" => {
                if let (Some(name), Some(sh)) = (self.icon_now.take(), sheet) {
                    self.push(sh, &with_points(book::CondKind::Icons(name), &self.icon_vo), &self.icon_look);
                }
            }
            b"calcext:color-scale" => {
                let kind = match self.scale.as_slice() {
                    [a, b] => Some(book::CondKind::Scale(a.clone(), None, b.clone())),
                    [a, m, b] => Some(book::CondKind::Scale(a.clone(), Some(m.clone()), b.clone())),
                    _ => None,
                };
                match (kind, sheet) {
                    (Some(kind), Some(sh)) => self.push(sh, &with_points(kind, &self.scale_vo), &Default::default()),
                    _ => rep_note(rep, "calcext:color-scale"),
                }
            }
            _ => {}
        }
    }
}

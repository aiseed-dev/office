//! Reads the conditional formats of a worksheet: the kinds the model holds; the rest is kept as
//! written.
use super::*;
use book::{BarExt, CondKind, CondLook, CondMore, CondOp, CondOpts, CondPeriod, CondRule, CondVo, CondVoKind};
use quick_xml::events::BytesStart;

pub(super) fn conditional(s: &str, sh: &mut Sheet, dxfs: &[CondLook]) {
    let mut r = Reader::from_str(s);
    let mut buf = Vec::new();
    let mut c = CondReader { s, sh, dxfs, sqref: Vec::new(), sqref_text: String::new(), rule: None, linked: Default::default(), ext: None, order: Vec::new() };
    loop {
        let at = r.buffer_position() as usize;
        let ev = r.read_event_into(&mut buf);
        let to = r.buffer_position() as usize;
        match ev {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => c.start(&e, at),
            // (`<formula/>` and `<x14:id/>` say nothing)
            Ok(Event::Empty(e)) if !matches!(local(e.name().as_ref()), b"formula" | b"id") => {
                c.start(&e, at);
                // A rule without children has no end event: it is whole at once
                if local(e.name().as_ref()) == b"cfRule" {
                    if let Some(rule) = c.rule.take() {
                        c.close(Rule { ext: None, ..rule }, to);
                    }
                }
            }
            Ok(Event::Text(t)) => c.text(&t.unescape().unwrap_or_default()),
            Ok(Event::End(e)) => c.end(local(e.name().as_ref()), to),
            _ => {}
        }
        buf.clear();
    }
    // The highest priority (the lowest number) comes first; the file has them in any order
    let mut at: Vec<usize> = (0..c.order.len()).collect();
    at.sort_by_key(|i| c.order[*i]);
    let mut rules: Vec<Option<CondRule>> = std::mem::take(&mut sh.cond).into_iter().map(Some).collect();
    sh.cond = at.into_iter().filter_map(|i| rules[i].take()).collect();
}

struct CondReader<'a> {
    s: &'a str,
    sh: &'a mut Sheet,
    dxfs: &'a [CondLook],
    /// Every range of the `sqref` (ECMA-376 18.3.1.18: a list of ranges), and its text
    sqref: Vec<(Pos, Pos)>,
    sqref_text: String,
    rule: Option<Rule>,
    /// The Excel 2010 extension: a rule names its `x14:cfRule` by a GUID, and the extension
    /// comes later in the sheet (ECMA-376 18.3.1.28, 18.3.1.49; MS-XLSX x14 data bar). These are the
    /// rules in `Sheet::cond` that name each GUID
    linked: std::collections::HashMap<String, std::ops::Range<usize>>,
    ext: Option<Extension>,
    /// The priority of each rule of `Sheet::cond`
    order: Vec<i64>,
}

/// The `x14:conditionalFormatting` that is open
struct Extension {
    /// Where it starts in the sheet
    at: usize,
    /// The ids of its rules, and whether all its rules went into the model
    ids: Vec<String>,
    used: bool,
    /// The rules that stand only here, and their ranges (`xm:sqref`, after them)
    rules: Vec<Rule>,
    sqref: String,
    in_sqref: bool,
}

/// What a rule is, as far as its attributes say it
enum Head {
    Whole(CondKind),
    /// `cellIs`, with its operator
    Compare(String),
    Bar,
    Scale,
    Icons,
    Formula,
    /// No kind of the model
    Other,
}

/// The `cfRule` that is open
struct Rule {
    head: Head,
    at: usize,
    priority: i64,
    dxf: Option<usize>,
    opts: CondOpts,
    formulas: Vec<String>,
    in_formula: bool,
    /// Inside an `x14:cfvo`, whose value is an `xm:f`
    in_point: bool,
    colors: Vec<String>,
    points: Vec<(String, String, bool)>,
    icons: Option<String>,
    /// The GUID of its extension
    link: String,
    in_link: bool,
    /// For an `x14:cfRule`: its id, its type, and what its children say of a bar
    ext: Option<ExtRule>,
}

#[derive(Default)]
struct ExtRule {
    id: String,
    kind: String,
    bar: BarExt,
    min_len: Option<u32>,
    max_len: Option<u32>,
    /// Where its `x14:dxf` starts and ends in the sheet
    dxf: (usize, usize),
}

fn flag(e: &BytesStart, k: &str, default: bool) -> bool {
    match attr(e, k).as_deref() {
        Some("1" | "true") => true,
        Some("0" | "false") => false,
        _ => default,
    }
}

fn number<T: std::str::FromStr>(e: &BytesStart, k: &str) -> Option<T> {
    attr(e, k).and_then(|v| v.parse().ok())
}

/// `rgb` without the two digits of its opacity
fn rgb_of(e: &BytesStart) -> Option<String> {
    attr(e, "rgb").map(|v| if v.len() == 8 { v[2..].to_string() } else { v })
}

fn ranges(sqref: &str) -> Vec<(Pos, Pos)> {
    let range = |v: &str| {
        let (a, b) = v.split_once(':').unwrap_or((v, v));
        Pos::parse(a).zip(Pos::parse(b))
    };
    sqref.split_whitespace().filter_map(range).collect()
}

impl CondReader<'_> {
    fn start(&mut self, e: &BytesStart, at: usize) {
        let full = e.name();
        let (n, x14) = (local(full.as_ref()), full.as_ref().starts_with(b"x14:"));
        match n {
            b"conditionalFormatting" if x14 => {
                self.ext = Some(Extension { at, ids: Vec::new(), used: true, rules: Vec::new(), sqref: String::new(), in_sqref: false });
                self.sqref.clear();
            }
            b"conditionalFormatting" => {
                self.sqref_text = attr(e, "sqref").unwrap_or_default();
                self.sqref = ranges(&self.sqref_text);
            }
            b"cfRule" => self.rule = Some(Rule::new(e, at, x14)),
            _ => match (&mut self.rule, &mut self.ext) {
                (Some(rule), _) => {
                    if let (Some(x), b"dxf") = (&mut rule.ext, n) {
                        x.dxf.0 = at;
                    }
                    rule.child(e, n, x14);
                }
                (None, Some(ext)) => ext.in_sqref = n == b"sqref",
                _ => {}
            },
        }
    }

    fn text(&mut self, t: &str) {
        let Some(rule) = &mut self.rule else {
            if let Some(ext) = self.ext.as_mut().filter(|x| x.in_sqref) {
                ext.sqref.push_str(t);
            }
            return;
        };
        if rule.in_link {
            rule.link.push_str(t.trim());
        } else if let (true, Some(p)) = (rule.in_point && rule.in_formula, rule.points.last_mut()) {
            p.1.push_str(t);
        } else if let (true, Some(f)) = (rule.in_formula, rule.formulas.last_mut()) {
            f.push_str(t);
        }
    }

    fn end(&mut self, n: &[u8], to: usize) {
        match n {
            b"cfRule" => {
                if let Some(rule) = self.rule.take() {
                    self.close(rule, to);
                }
            }
            b"conditionalFormatting" => match self.ext.take() {
                Some(x) => self.close_extension(x, to),
                None => self.sqref.clear(),
            },
            _ => {
                if let Some(rule) = &mut self.rule {
                    rule.in_formula &= !matches!(n, b"formula" | b"f");
                    rule.in_point &= n != b"cfvo";
                    if let (Some(x), b"dxf") = (&mut rule.ext, n) {
                        x.dxf.1 = to;
                    }
                    rule.in_link &= n != b"id";
                }
            }
        }
    }

    /// Puts a whole rule into the model; the text of its element ends at `to`
    fn close(&mut self, rule: Rule, to: usize) {
        if let Some(x) = &rule.ext {
            if self.linked.contains_key(&x.id) {
                self.extend(rule.ext.unwrap_or_default());
            } else if let Some(ext) = &mut self.ext {
                ext.ids.push(x.id.clone());
                ext.rules.push(rule);
            }
            return;
        }
        let before = self.sh.cond.len();
        if let Some(kind) = rule.kind() {
            let mut look = rule.dxf.and_then(|i| self.dxfs.get(i).cloned()).unwrap_or_default();
            look.src_dxf = rule.dxf.filter(|&i| i < self.dxfs.len());
            look.opts = rule.opts;
            let sqref = std::mem::take(&mut self.sqref);
            self.put(kind, look, &sqref, rule.priority);
            self.sqref = sqref;
        } else if !self.sqref.is_empty() {
            // A rule that cannot be held is kept as the file wrote it
            let text = format!("<conditionalFormatting sqref=\"{}\">{}</conditionalFormatting>", self.sqref_text, &self.s[rule.at..to]);
            self.sh.cond_raw.push(strip_rev_attrs(&text));
        }
        let put = before..self.sh.cond.len();
        if !rule.link.is_empty() && !put.is_empty() {
            self.linked.insert(rule.link, put);
        }
    }

    /// One rule for each range of the `sqref`. Its formula was written for the top left cell of the
    /// rectangle around all of them
    fn put(&mut self, kind: CondKind, look: CondLook, sqref: &[(Pos, Pos)], priority: i64) {
        let top = sqref.iter().map(|r| r.0.row.min(r.1.row)).min().unwrap_or(0) as i64;
        let left = sqref.iter().map(|r| r.0.col.min(r.1.col)).min().unwrap_or(0) as i64;
        self.sh.cond.extend(sqref.iter().map(|&range| {
            let kind = kind.moved(range.0.row as i64 - top, range.0.col as i64 - left);
            CondRule { range, kind, look: look.clone() }
        }));
        self.order.resize(self.sh.cond.len(), priority);
    }

    /// The extension goes to the rules that name it
    fn extend(&mut self, x: ExtRule) {
        let rules = self.linked.get(&x.id).map(|at| &mut self.sh.cond[at.clone()]);
        let mut used = false;
        for rule in rules.into_iter().flatten() {
            let opts = &mut rule.look.opts;
            if x.kind == "dataBar" {
                opts.min_len = x.min_len;
                opts.max_len = x.max_len;
                opts.bar = Some(Box::new(x.bar.clone()));
                used = true;
            } else {
                // Any other extension (an icon set of one's own icons, a
                // rule of formulas) is kept as written, named by the rule
                opts.x14_id = Some(x.id.clone());
            }
        }
        if let Some(ext) = &mut self.ext {
            ext.used &= used;
            ext.ids.push(x.id);
        }
    }

    /// The end of an `x14:conditionalFormatting`. What the model holds is written again from the
    /// model; the rest is kept, named by a rule of the model or on its own
    fn close_extension(&mut self, x: Extension, to: usize) {
        let sqref = ranges(&x.sqref);
        let kinds: Option<Vec<CondKind>> = x.rules.iter().map(Rule::kind_alone).collect();
        if let (true, false, Some(kinds)) = (x.used, sqref.is_empty() && !x.rules.is_empty(), kinds) {
            for (rule, kind) in x.rules.into_iter().zip(kinds) {
                let (from, to) = rule.ext.as_ref().map_or((0, 0), |e| e.dxf);
                let dxf = strip_rev_attrs(self.s.get(from..to).unwrap_or(""));
                let mut look = x14_look(&dxf, &[]).unwrap_or_default();
                look.opts = CondOpts { x14: Some(dxf), ..rule.opts };
                self.put(kind, look, &sqref, rule.priority);
            }
            return;
        }
        let named = |id: &String| self.sh.cond.iter().any(|c| c.look.opts.x14_id.as_ref() == Some(id));
        let link = x.ids.into_iter().find(named);
        self.sh.cond_x14_raw.push((link, strip_rev_attrs(&self.s[x.at..to])));
    }
}

/// The look of an `x14:dxf`, the text of the element
pub(in crate::xlsx) fn x14_look(dxf: &str, theme: &[String]) -> Option<CondLook> {
    parse_dxfs(&format!("<dxfs>{}</dxfs>", dxf.replace("x14:dxf", "dxf")), theme).pop()
}

impl Rule {
    fn new(e: &BytesStart, at: usize, x14: bool) -> Rule {
        let kind = attr(e, "type").unwrap_or_default();
        Rule {
            head: Head::new(e, &kind),
            at,
            priority: number(e, "priority").unwrap_or(i64::MAX),
            dxf: number(e, "dxfId"),
            opts: CondOpts { stop: flag(e, "stopIfTrue", false), ..Default::default() },
            formulas: Vec::new(),
            in_formula: false,
            in_point: false,
            colors: Vec::new(),
            points: Vec::new(),
            icons: None,
            link: String::new(),
            in_link: false,
            ext: x14.then(|| ExtRule { id: attr(e, "id").unwrap_or_default(), kind, ..Default::default() }),
        }
    }

    /// The start of an element inside the rule
    fn child(&mut self, e: &BytesStart, n: &[u8], x14: bool) {
        if let (Some(x), true) = (&mut self.ext, x14) {
            x.child(e, n);
        }
        match n {
            b"formula" | b"f" => {
                if !self.in_point {
                    self.formulas.push(String::new());
                }
                self.in_formula = true;
            }
            b"id" if x14 => {
                self.link.clear();
                self.in_link = true;
            }
            b"dataBar" if !x14 => {
                self.opts.min_len = number(e, "minLength");
                self.opts.max_len = number(e, "maxLength");
                self.opts.hide_value = !flag(e, "showValue", true);
            }
            b"iconSet" => {
                self.icons = attr(e, "iconSet");
                self.opts.hide_value = !flag(e, "showValue", true);
                self.opts.reverse = flag(e, "reverse", false);
                self.opts.not_percent = !flag(e, "percent", true);
            }
            // An icon of one's own for a level
            b"cfIcon" => self.opts.icons.push((attr(e, "iconSet").unwrap_or_default(), number(e, "iconId").unwrap_or(0))),
            b"cfvo" => {
                let text = |k: &str| attr(e, k).unwrap_or_default();
                self.points.push((text("type"), text("val"), attr(e, "gte").as_deref() != Some("0")));
                self.in_point = x14;
            }
            // A theme colour is resolved when the theme is known (`resolve_theme_colours`)
            b"color" => {
                let theme = || attr(e, "theme").map(|t| format!("theme:{t}:{}", attr(e, "tint").unwrap_or_default()));
                self.colors.extend(rgb_of(e).or_else(theme));
            }
            _ => {}
        }
    }

    /// The kind of a rule that stands only in the extension. Bars and scales are written there in
    /// another way and are not held
    fn kind_alone(&self) -> Option<CondKind> {
        if matches!(self.head, Head::Bar | Head::Scale) { None } else { self.kind() }
    }

    fn kind(&self) -> Option<CondKind> {
        let first = || self.formulas.first().map(|f| f.trim()).filter(|f| !f.is_empty()).map(String::from);
        match &self.head {
            Head::Whole(k) => Some(match (text_of(k), first()) {
                // The formula of the file decides, not `text`: it may look for the text of a cell, or
                // test something else. Such a rule is held by its formula
                (Some(t), Some(f)) if !f.contains(&format!("\"{}\"", t.replace('"', "\"\""))) => CondKind::Formula(f),
                _ => k.clone(),
            }),
            Head::Bar => Some(self.graded(CondKind::Bar(self.colors.first().cloned().unwrap_or_else(|| "638EC6".into())))),
            Head::Scale => match self.colors.as_slice() {
                [lo, hi] => Some(self.graded(CondKind::Scale(lo.clone(), None, hi.clone()))),
                [lo, m, hi] => Some(self.graded(CondKind::Scale(lo.clone(), Some(m.clone()), hi.clone()))),
                _ => None,
            },
            // The points of the file are kept, so that a save does not change them
            Head::Icons => Some(self.graded(CondKind::Icons(self.icons.clone().unwrap_or_else(|| "3TrafficLights1".into())))),
            // The formula is kept as written for the top left cell of the range. (Excel looks at no
            // second one)
            Head::Formula => first().map(CondKind::Formula),
            Head::Compare(op) => {
                let nums: Vec<f64> = self.formulas.iter().filter_map(|t| t.trim().parse().ok()).collect();
                match (CondOp::from_xlsx(op), nums.as_slice()) {
                    (Some(op), [v, ..]) => Some(CondKind::Cmp(op, *v)),
                    // The operand is no plain number: a text or a reference
                    (Some(op), []) => first().map(|f| CondKind::Cell(op, f)),
                    (None, [lo, hi]) if op == "between" || op == "notBetween" => Some(CondKind::Between(*lo, *hi, op == "notBetween")),
                    _ => None,
                }
            }
            Head::Other => None,
        }
    }

    /// The points (`cfvo`) of a bar or a scale, kept when they are not the defaults
    fn graded(&self, k: CondKind) -> CondKind {
        let point = |(t, v, gte): &(String, String, bool)| {
            let kind = CondVoKind::from_xlsx(t)?;
            let val = if matches!(kind, CondVoKind::Min | CondVoKind::Max) { String::new() } else { v.clone() };
            Some(CondVo { kind, val, gte: *gte })
        };
        match self.points.iter().map(point).collect::<Option<Vec<CondVo>>>() {
            Some(v) => k.with_vos(v),
            None => k,
        }
    }
}

/// The text that a rule of the kinds "contains", "begins with", … looks for
fn text_of(k: &CondKind) -> Option<&str> {
    match k {
        CondKind::Text(t) => Some(t),
        CondKind::More(CondMore::Begins(t) | CondMore::Ends(t) | CondMore::NotContains(t)) => Some(t),
        _ => None,
    }
}

impl Head {
    fn new(e: &BytesStart, kind: &str) -> Head {
        let is = |k: &str, v: &str| attr(e, k).as_deref() == Some(v);
        let text = || attr_un(e, "text").unwrap_or_default();
        Head::Whole(match kind {
            "cellIs" => return Head::Compare(attr(e, "operator").unwrap_or_default()),
            "dataBar" => return Head::Bar,
            "colorScale" => return Head::Scale,
            "iconSet" => return Head::Icons,
            "expression" => return Head::Formula,
            "containsText" => CondKind::Text(text()),
            "duplicateValues" => CondKind::Dup(false),
            "uniqueValues" => CondKind::Dup(true),
            "top10" => {
                let (n, bottom) = (number(e, "rank").unwrap_or(10), is("bottom", "1"));
                if is("percent", "1") { CondKind::More(CondMore::TopPercent(n, bottom)) } else { CondKind::Top(n, bottom) }
            }
            "aboveAverage" => {
                let (below, equal) = (is("aboveAverage", "0"), is("equalAverage", "1"));
                match number::<u32>(e, "stdDev").unwrap_or(0).min(3) as _ {
                    0 if !equal => CondKind::Avg(below),
                    std => CondKind::More(CondMore::AvgEx { below, equal, std }),
                }
            }
            "beginsWith" => CondKind::More(CondMore::Begins(text())),
            "endsWith" => CondKind::More(CondMore::Ends(text())),
            "notContainsText" => CondKind::More(CondMore::NotContains(text())),
            "containsBlanks" | "notContainsBlanks" => CondKind::More(CondMore::Blanks(kind == "containsBlanks")),
            "containsErrors" | "notContainsErrors" => CondKind::More(CondMore::Errors(kind == "containsErrors")),
            "timePeriod" => match attr(e, "timePeriod").and_then(|v| CondPeriod::from_xlsx(&v)) {
                Some(p) => CondKind::More(CondMore::Period(p)),
                None => return Head::Other,
            },
            _ => return Head::Other,
        })
    }
}

impl ExtRule {
    fn child(&mut self, e: &BytesStart, n: &[u8]) {
        let bar = &mut self.bar;
        let one_of = |k: &str, list: [&str; 2]| attr(e, k).filter(|v| list.contains(&v.as_str()));
        match n {
            b"dataBar" => {
                self.min_len = Some(number(e, "minLength").unwrap_or(0));
                self.max_len = Some(number(e, "maxLength").unwrap_or(100));
                bar.solid = !flag(e, "gradient", true);
                bar.border = flag(e, "border", false);
                bar.neg_same_fill = flag(e, "negativeBarColorSameAsPositive", false);
                bar.neg_border_own = !flag(e, "negativeBarBorderColorSameAsPositive", true);
                bar.axis = one_of("axisPosition", ["middle", "none"]);
                bar.direction = one_of("direction", ["leftToRight", "rightToLeft"]);
            }
            b"borderColor" => bar.border_color = rgb_of(e),
            b"negativeFillColor" => bar.neg_fill = rgb_of(e),
            b"negativeBorderColor" => bar.neg_border_color = rgb_of(e),
            b"axisColor" => bar.axis_color = rgb_of(e),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(xml: &str) -> Vec<(String, CondKind)> {
        let mut sh = Sheet::new("a");
        conditional(&format!("<worksheet>{xml}</worksheet>"), &mut sh, &[]);
        sh.cond.iter().map(|r| (format!("{}:{}", r.range.0.a1(), r.range.1.a1()), r.kind.clone())).collect()
    }

    /// The formula is written for the top left cell of the rectangle around all ranges
    #[test]
    fn the_formula_of_a_rule_with_several_ranges_moves_with_them() {
        let got = rules(
            r#"<conditionalFormatting sqref="C5:D6 B7 E3">
            <cfRule type="expression" priority="1"><formula>AND(B3&gt;$A$1,$B3=1,B$3=2)</formula></cfRule>
            <cfRule type="cellIs" operator="lessThan" priority="2"><formula>B2</formula></cfRule>
            <cfRule type="cellIs" operator="lessThan" priority="3"><formula>5</formula></cfRule>
            </conditionalFormatting>"#,
        );
        let f = |r: &str, f: &str| (r.to_string(), CondKind::Formula(f.into()));
        assert_eq!(
            got[..3],
            [
                f("C5:D6", "AND(C5>$A$1,$B5=1,C$3=2)"),
                f("B7:B7", "AND(B7>$A$1,$B7=1,B$3=2)"),
                f("E3:E3", "AND(E3>$A$1,$B3=1,E$3=2)"),
            ]
        );
        let c = |f: &str| CondKind::Cell(CondOp::Lt, f.into());
        assert_eq!(got[3..6].iter().map(|r| r.1.clone()).collect::<Vec<_>>(), [c("C4"), c("B6"), c("E2")]);
        assert!(got[6..].iter().all(|r| r.1 == CondKind::Cmp(CondOp::Lt, 5.0)));
    }

    #[test]
    fn a_rule_for_a_text_holds_the_text_or_its_own_formula() {
        let one = |ty: &str, text: &str, f: &str| {
            let xml = format!(r#"<conditionalFormatting sqref="C2:C9"><cfRule type="{ty}" priority="1" text="{text}">{f}</cfRule></conditionalFormatting>"#);
            rules(&xml).remove(0).1
        };
        let text = |t: &str| CondKind::Text(t.into());
        let formula = |t: &str| CondKind::Formula(t.into());
        assert_eq!(one("containsText", "a &amp; b", "<formula>NOT(ISERROR(SEARCH(\"a &amp; b\",C2)))</formula>"), text("a & b"));
        assert_eq!(one("containsText", "a&quot;b", "<formula>NOT(ISERROR(SEARCH(\"a\"\"b\",C2)))</formula>"), text("a\"b"));
        assert_eq!(one("containsText", "a", ""), text("a"));
        // The text of a cell is looked for, or something else is tested
        assert_eq!(one("containsText", "$F$1", "<formula>NOT(ISERROR(SEARCH($F$1,C2)))</formula>"), formula("NOT(ISERROR(SEARCH($F$1,C2)))"));
        assert_eq!(one("containsText", "abc", "<formula>LEN(C2)&gt;3</formula>"), formula("LEN(C2)>3"));
        assert_eq!(one("beginsWith", "$F$1", "<formula>LEFT(C2,LEN($F$1))=$F$1</formula>"), formula("LEFT(C2,LEN($F$1))=$F$1"));
        assert_eq!(one("endsWith", "x", "<formula>RIGHT(C2,LEN(\"x\"))=\"x\"</formula>"), CondKind::More(CondMore::Ends("x".into())));
    }
}

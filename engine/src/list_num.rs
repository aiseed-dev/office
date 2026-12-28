//! The numbers of the lists of a docx (`numbering.xml`, ECMA-376 Part 1, 17.9).
//!
//! A mark such as `1.2.` shows the numbers of several levels, each in the format of its own level,
//! so the paragraph alone does not say it: the document keeps the definition of each `w:num`
//! ([`ListDef`]), and [`ListCounts`] counts through the document. The lists (`w:num`) that name one
//! `w:abstractNum` count together (the example of 17.9.26), in the cells of tables as well.

use crate::ListNumFmt;
use std::collections::BTreeMap;

/// One level of a list (`w:lvl`, 17.9.6)
#[derive(Debug, Clone, PartialEq)]
pub struct ListLevelDef {
    /// `w:start` (17.9.25)
    pub start: i32,
    pub fmt: ListNumFmt,
    pub bullet: bool,
    /// `w:lvlText` (17.9.11): `%1` to `%9` are the numbers of the levels
    pub text: String,
    /// `w:lvlRestart` (17.9.10): the level, from 1, whose items start this one again; 0 is never.
    /// `None` is any level above this one
    pub restart: Option<u8>,
    /// `w:isLgl` (17.9.4): every number of the mark is 1, 2, 3
    pub legal: bool,
    /// `w:startOverride` of the `w:num` (17.9.26): the number of its first item at this level
    pub start_override: Option<i32>,
    /// `w:suff` (17.9.28)
    pub suff: crate::Suff,
    /// The indents of the level (`w:lvl/w:pPr/w:ind`, 17.9.23), in twips: the left one and that of
    /// the first line (negative when it hangs). `None` when the level states none
    pub ind: Option<(i32, i32)>,
    /// The colour, the size and the place of the mark (`w:lvl/w:rPr`, 17.9.24, and `w:lvlJc`, 17.9.7)
    pub color: Option<String>,
    pub size_pt: Option<f32>,
    pub jc: f32,
}

impl Default for ListLevelDef {
    fn default() -> Self {
        // (17.9.25: a level that states no start begins at 0)
        ListLevelDef {
            start: 0,
            fmt: ListNumFmt::Decimal,
            bullet: false,
            text: String::new(),
            restart: None,
            legal: false,
            start_override: None,
            suff: crate::Suff::Tab,
            ind: None,
            color: None,
            size_pt: None,
            jc: 0.0,
        }
    }
}

impl crate::Paragraph {
    /// Makes the paragraph an item of `level` of the list `id`, which `def` defines: the mark and
    /// the indents are those of the level, and an indent of the paragraph's own goes, as in
    /// Euro-Office (sdkjs `Paragraph.IndDecNumberingLevel`)
    pub fn set_docx_level(&mut self, id: u32, def: &ListDef, level: usize) {
        let level = level.min(8);
        let l = &def.levels[level];
        self.list = if l.bullet { crate::ListKind::Bullet } else { crate::ListKind::Number };
        self.list_id = Some(id);
        self.list_off = false;
        self.indent = level as u8;
        self.list_level = Some(crate::ListLevel { level: level as u8, indent_at_read: level as u8 });
        self.list_text = Some(l.text.clone());
        self.list_fmt = Some(l.fmt);
        self.list_color = l.color.clone();
        self.list_size_pt = l.size_pt;
        self.list_jc = l.jc;
        self.list_no_tab = l.suff != crate::Suff::Tab;
        (self.left_twips, self.first_line_twips) = l.ind.unwrap_or((0, 0));
        self.first_line_chars = None;
        // The right indent is the paragraph's own (`w:ind` stays when it says one)
        self.indent_explicit = false;
        self.ind_chars = None;
        if self.right_twips != 0 {
            self.state_indent(&[1]);
        }
    }
}

/// A list of a docx (`w:num`, 17.9.15)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListDef {
    /// The lists with the same value count together (`w:abstractNumId`)
    pub shared: u32,
    pub levels: [ListLevelDef; 9],
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Count {
    n: [i32; 9],
    last: usize,
    /// The levels of each list whose `w:startOverride` was used
    begun: Vec<(u32, usize)>,
}

/// The numbers the lists have now, from the top of the document on
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListCounts {
    lists: BTreeMap<u32, Count>,
}

impl ListCounts {
    /// Counts an item of the list `id` at `level`, and gives its mark. `None` for a level that
    /// shows none
    pub fn next(&mut self, id: u32, def: &ListDef, level: usize) -> Option<String> {
        let level = level.min(8);
        let fresh = !self.lists.contains_key(&def.shared);
        let c = self.lists.entry(def.shared).or_default();
        let before = |k: usize| def.levels[k].start - 1;
        if fresh {
            for k in 0..9 {
                c.n[k] = before(k) + i32::from(k < level);
            }
        } else if level < c.last {
            for k in level + 1..9 {
                // A restart level that is not above the level itself does not count (17.9.10)
                let from = def.levels[k].restart.filter(|r| *r as usize <= k).map_or(k, usize::from);
                if level < from {
                    c.n[k] = before(k);
                }
            }
        } else {
            // The levels passed over have their first number
            for k in c.last + 1..level {
                c.n[k] += 1;
            }
        }
        c.n[level] += 1;
        if let Some(v) = def.levels[level].start_override {
            if !c.begun.contains(&(id, level)) {
                c.begun.push((id, level));
                c.n[level] = v;
            }
        }
        c.last = level;
        def.mark(&c.n, level)
    }
}

impl ListDef {
    /// The mark of an item at `level` when the levels have the numbers `n`
    fn mark(&self, n: &[i32; 9], level: usize) -> Option<String> {
        let d = &self.levels[level];
        let mut out = String::with_capacity(d.text.len() + 2);
        let mut it = d.text.chars().peekable();
        while let Some(c) = it.next() {
            match (c, it.peek().and_then(|d| d.to_digit(10))) {
                ('%', Some(k @ 1..=9)) => {
                    it.next();
                    let k = k as usize - 1;
                    // The number of a deeper level is left out (17.9.11)
                    if k <= level && !self.levels[k].bullet {
                        let fmt = if d.legal && self.levels[k].fmt != ListNumFmt::Nothing { ListNumFmt::Decimal } else { self.levels[k].fmt };
                        out.push_str(&fmt.text_of(n[k].max(0) as usize));
                    }
                }
                _ => out.push(c),
            }
        }
        if out.is_empty() {
            return None;
        }
        if d.suff == crate::Suff::Space {
            out.push(' ');
        }
        Some(out)
    }
}

impl crate::Document {
    /// The document as a text format writes it: an item at a level of a docx list that shows no
    /// mark (`w:numFmt` `none`) is an ordinary paragraph there. `None` when there is no such item
    pub(crate) fn without_empty_marks(&self) -> Option<crate::Document> {
        let unmarked = |p: &crate::Paragraph| p.list != crate::ListKind::None && p.list_text.as_deref() == Some("");
        let mut any = false;
        crate::each_paragraph(&self.blocks, &mut |p| any |= unmarked(p));
        if !any {
            return None;
        }
        let mut doc = self.clone();
        crate::each_paragraph_mut(&mut doc.blocks, &mut |p| {
            if unmarked(p) {
                p.list = crate::ListKind::None;
            }
        });
        Some(doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ListNumFmt as F;

    fn def(shared: u32, levels: &[(F, &str)]) -> ListDef {
        let mut d = ListDef { shared, ..Default::default() };
        for (k, (fmt, text)) in levels.iter().enumerate() {
            d.levels[k] = ListLevelDef { start: 1, fmt: *fmt, text: text.to_string(), ..Default::default() };
        }
        d
    }

    fn marks(items: &[(u32, &ListDef, usize)]) -> Vec<String> {
        let mut c = ListCounts::default();
        items.iter().map(|(id, d, l)| c.next(*id, d, *l).unwrap_or_default()).collect()
    }

    #[test]
    fn each_level_shows_its_own_number_and_format() {
        let d = def(0, &[(F::UpperRoman, "%1."), (F::Decimal, "%1.%2"), (F::LowerLetter, "%1.%2.%3)")]);
        let got = marks(&[(1, &d, 0), (1, &d, 1), (1, &d, 1), (1, &d, 2), (1, &d, 2), (1, &d, 0), (1, &d, 1)]);
        assert_eq!(got, ["I.", "I.1", "I.2", "I.2.a)", "I.2.b)", "II.", "II.1"]);
        let mut legal = d.clone();
        legal.levels[1].legal = true;
        assert_eq!(marks(&[(1, &legal, 0), (1, &legal, 1)]), ["I.", "1.1"]);
        // A level that was passed over has its first number
        assert_eq!(marks(&[(1, &d, 0), (1, &d, 2), (1, &d, 1)]), ["I.", "I.1.a)", "I.2"]);
    }

    #[test]
    fn starts_and_restarts_are_followed() {
        let mut d = def(0, &[(F::Decimal, "第%1条"), (F::Decimal, "%2"), (F::Decimal, "%3")]);
        d.levels[0].start = 3;
        d.levels[2].restart = Some(1);
        let got = marks(&[(1, &d, 0), (1, &d, 1), (1, &d, 2), (1, &d, 1), (1, &d, 2), (1, &d, 0), (1, &d, 1), (1, &d, 2)]);
        assert_eq!(got, ["第3条", "1", "1", "2", "2", "第4条", "1", "1"]);
        d.levels[1].restart = Some(0);
        assert_eq!(marks(&[(1, &d, 0), (1, &d, 1), (1, &d, 0), (1, &d, 1)]), ["第3条", "1", "第4条", "2"]);
    }

    /// The example of ECMA-376 17.9.26
    #[test]
    fn lists_of_one_definition_count_together() {
        let five = def(4, &[(F::Decimal, "%1")]);
        let mut six = five.clone();
        six.levels[0].start_override = Some(1);
        assert_eq!(marks(&[(5, &five, 0), (5, &five, 0), (6, &six, 0), (5, &five, 0), (6, &six, 0)]), ["1", "2", "1", "2", "3"]);
        let other = def(7, &[(F::Decimal, "%1")]);
        assert_eq!(marks(&[(5, &five, 0), (8, &other, 0), (5, &five, 0)]), ["1", "1", "2"]);
    }

    #[test]
    fn number_formats_of_japanese_lists() {
        let n = |f: F, v: &[usize]| v.iter().map(|n| f.text_of(*n)).collect::<Vec<_>>().join(" ");
        assert_eq!(n(F::DecimalFullWidth, &[1, 10]), "１ １０");
        assert_eq!(n(F::DecimalEnclosedCircle, &[1, 20, 21]), "① ⑳ 21");
        assert_eq!(n(F::AiueoFullWidth, &[1, 5, 6, 45, 46, 47]), "ア オ カ ヲ ン ア");
        assert_eq!(n(F::Aiueo, &[1, 44, 45, 46]), "ｱ ﾜ ｦ ﾝ");
        assert_eq!(n(F::IrohaFullWidth, &[1, 2, 3, 47, 48]), "イ ロ ハ ス ン");
        assert_eq!(n(F::JapaneseCounting, &[1, 10, 11, 20, 105, 1234]), "一 十 十一 二十 百五 千二百三十四");
        assert_eq!(n(F::IdeographDigital, &[1, 10, 25]), "一 一〇 二五");
        assert_eq!(n(F::IdeographTraditional, &[1, 2, 10]), "甲 乙 癸");
        assert_eq!(n(F::NumberInDash, &[3]), "- 3 -");
        for name in ["decimalFullWidth", "aiueo", "iroha", "irohaFullWidth", "japaneseCounting", "none", "upperRoman"] {
            assert_eq!(F::of(name).name(), name);
        }
    }
}

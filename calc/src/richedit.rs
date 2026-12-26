//! Rich text of a cell while it is edited: the text with the runs that differ from the cell's
//! own format (Excel's `<r><rPr>` of a shared string, ECMA-376 18.4.4). The run list always
//! covers the text it was last made for; `reconcile` carries it over to the text the editor
//! holds now, so the editor itself stays a plain text box.

use book::{CellFormat, RichRun, RunPosition};

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RichEdit {
    pub text: String,
    pub runs: Vec<RichRun>,
}

/// The position of the text of a format: raised, lowered or on the line
fn vert_of(f: &CellFormat) -> RunPosition {
    if f.superscript {
        RunPosition::Superscript
    } else if f.subscript {
        RunPosition::Subscript
    } else {
        RunPosition::Baseline
    }
}

fn attrs(r: &RichRun) -> RichRun {
    RichRun { text: String::new(), ..r.clone() }
}

impl RichEdit {
    /// One run with no overrides, for a text of the cell's own format
    pub fn plain(text: &str) -> Self {
        RichEdit { text: text.to_string(), runs: Vec::new() }
    }

    pub fn from_runs(runs: &[RichRun]) -> Self {
        RichEdit { text: runs.iter().map(|r| r.text.as_str()).collect(), runs: runs.to_vec() }
    }

    fn expand(&self) -> Vec<(char, RichRun)> {
        if self.runs.is_empty() {
            return self.text.chars().map(|c| (c, RichRun::default())).collect();
        }
        self.runs.iter().flat_map(|r| {
            let a = attrs(r);
            r.text.chars().map(move |c| (c, a.clone()))
        }).collect()
    }

    fn group(chars: Vec<(char, RichRun)>) -> (String, Vec<RichRun>) {
        let text: String = chars.iter().map(|(c, _)| *c).collect();
        let mut runs: Vec<RichRun> = Vec::new();
        for (c, a) in chars {
            match runs.last_mut() {
                Some(last) if attrs(last) == a => last.text.push(c),
                _ => runs.push(RichRun { text: c.to_string(), ..a }),
            }
        }
        // A text with no override at all has no runs
        if runs.iter().all(|r| attrs(r) == RichRun::default()) {
            runs.clear();
        }
        (text, runs)
    }

    /// The runs of the text the editor holds now. What was typed or deleted is found by
    /// comparing both texts from the start and from the end; new characters take the look of
    /// the character in front of them (of the first one at the start).
    pub fn reconcile(&mut self, now: &str) {
        if self.text == now {
            return;
        }
        let old = self.expand();
        let new: Vec<char> = now.chars().collect();
        let mut p = 0;
        while p < old.len() && p < new.len() && old[p].0 == new[p] {
            p += 1;
        }
        let mut s = 0;
        while s < old.len() - p && s < new.len() - p && old[old.len() - 1 - s].0 == new[new.len() - 1 - s] {
            s += 1;
        }
        let like = if p > 0 { old.get(p - 1) } else { old.first() }.map(|x| x.1.clone()).unwrap_or_default();
        let mut out: Vec<(char, RichRun)> = Vec::with_capacity(new.len());
        out.extend(old[..p].iter().cloned());
        out.extend(new[p..new.len() - s].iter().map(|c| (*c, like.clone())));
        out.extend(old[old.len() - s..].iter().cloned());
        let (text, runs) = Self::group(out);
        self.text = text;
        self.runs = runs;
    }

    /// The format of the character at `i` (a character index): the cell's, with the run's
    /// overrides on top
    pub fn look_at(&self, i: usize, base: &CellFormat) -> CellFormat {
        let chars = self.expand();
        let mut f = base.clone();
        if let Some((_, a)) = chars.get(i.min(chars.len().saturating_sub(1))) {
            if let Some(v) = a.bold { f.bold = v }
            if let Some(v) = a.italic { f.italic = v }
            if let Some(v) = a.underline { f.underline = v }
            if let Some(v) = a.strike { f.strike = v }
            match a.vert {
                Some(RunPosition::Superscript) => (f.superscript, f.subscript) = (true, false),
                Some(RunPosition::Subscript) => (f.superscript, f.subscript) = (false, true),
                Some(RunPosition::Baseline) => (f.superscript, f.subscript) = (false, false),
                None => {}
            }
            if let Some(v) = a.size_pt { f.size_c = Some((v * 100.0).round() as u32) }
            if let Some(v) = &a.font { f.font = Some(v.clone()) }
            if let Some(v) = &a.color { f.color = Some(v.clone()) }
        }
        f
    }

    /// Gives the characters `a..b` (character indexes) the attributes in which `new` differs
    /// from `old`. An attribute equal to the cell's own goes back to "follow the cell".
    pub fn restyle(&mut self, a: usize, b: usize, old: &CellFormat, new: &CellFormat, base: &CellFormat) {
        let mut chars = self.expand();
        let b = b.min(chars.len());
        for (_, r) in chars.iter_mut().take(b).skip(a) {
            if new.bold != old.bold { r.bold = Some(new.bold) }
            if new.italic != old.italic { r.italic = Some(new.italic) }
            if new.underline != old.underline { r.underline = Some(new.underline) }
            if new.strike != old.strike { r.strike = Some(new.strike) }
            if (new.superscript, new.subscript) != (old.superscript, old.subscript) { r.vert = Some(vert_of(new)) }
            if new.size_c != old.size_c { r.size_pt = new.size_c.map(|c| c as f32 / 100.0) }
            if new.font != old.font { r.font = new.font.clone() }
            if new.color != old.color { r.color = new.color.clone() }
            // Back to the cell's own value: no override
            if r.bold == Some(base.bold) { r.bold = None }
            if r.italic == Some(base.italic) { r.italic = None }
            if r.underline == Some(base.underline) { r.underline = None }
            if r.strike == Some(base.strike) { r.strike = None }
            if r.vert == Some(vert_of(base)) { r.vert = None }
            if r.size_pt.is_some() && r.size_pt.map(|v| (v * 100.0).round() as u32) == base.size_c { r.size_pt = None }
            if r.font.is_some() && r.font == base.font { r.font = None }
            if r.color.is_some() && r.color == base.color { r.color = None }
        }
        let (text, runs) = Self::group(chars);
        self.text = text;
        self.runs = runs;
    }

    /// True when no run differs from the cell's own format
    #[cfg(test)]
    pub fn is_plain(&self) -> bool {
        self.runs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold(on: bool) -> (CellFormat, CellFormat) {
        let old = CellFormat::default();
        let new = CellFormat { bold: on, ..CellFormat::default() };
        (old, new)
    }

    #[test]
    fn a_part_of_the_text_gets_its_own_run() {
        let mut r = RichEdit::plain("abcdef");
        let (old, new) = bold(true);
        r.restyle(4, 6, &old, &new, &CellFormat::default());
        assert_eq!(r.runs.len(), 2);
        assert_eq!((r.runs[0].text.as_str(), r.runs[0].bold), ("abcd", None));
        assert_eq!((r.runs[1].text.as_str(), r.runs[1].bold), ("ef", Some(true)));
        // Taking it off again leaves no run at all
        let (old, new) = bold(false);
        let was = CellFormat { bold: true, ..CellFormat::default() };
        let _ = was;
        r.restyle(4, 6, &CellFormat { bold: true, ..old }, &new, &CellFormat::default());
        assert!(r.is_plain());
        assert_eq!(r.text, "abcdef");
    }

    #[test]
    fn typing_goes_on_in_the_look_of_the_character_before() {
        let mut r = RichEdit::plain("abcd");
        let (old, new) = bold(true);
        r.restyle(2, 4, &old, &new, &CellFormat::default());
        r.reconcile("abcdXY");
        assert_eq!(r.runs.len(), 2);
        assert_eq!((r.runs[1].text.as_str(), r.runs[1].bold), ("cdXY", Some(true)));
        // Deleting inside a run shrinks it; typing in the plain part stays plain
        r.reconcile("aZbcdXY");
        assert_eq!((r.runs[0].text.as_str(), r.runs[0].bold), ("aZb", None));
        r.reconcile("aZXY");
        assert_eq!(r.text, "aZXY");
        assert_eq!(r.runs.iter().map(|x| x.text.as_str()).collect::<String>(), "aZXY");
    }

    #[test]
    fn the_look_of_a_character_is_the_cell_with_the_run_on_top() {
        let mut r = RichEdit::plain("ab");
        let (old, new) = bold(true);
        r.restyle(1, 2, &old, &new, &CellFormat::default());
        assert!(!r.look_at(0, &CellFormat::default()).bold);
        assert!(r.look_at(1, &CellFormat::default()).bold);
    }

    #[test]
    fn letters_can_be_raised_and_lowered_on_their_own() {
        let mut r = RichEdit::plain("m2 H2O");
        let base = CellFormat::default();
        let up = CellFormat { superscript: true, ..CellFormat::default() };
        let down = CellFormat { subscript: true, ..CellFormat::default() };
        r.restyle(1, 2, &base, &up, &base);
        r.restyle(4, 5, &base, &down, &base);
        assert_eq!(r.runs.len(), 5);
        assert_eq!(r.runs[1].vert, Some(RunPosition::Superscript));
        assert_eq!(r.runs[3].vert, Some(RunPosition::Subscript));
        assert!(r.look_at(1, &base).superscript && !r.look_at(1, &base).subscript);
        assert!(r.look_at(4, &base).subscript);
        assert!(!r.look_at(0, &base).superscript);
        // Taking the raising off leaves no override of the cell's own look
        r.restyle(1, 2, &up, &base, &base);
        assert_eq!(r.runs[0].text, "m2 H");
    }
}

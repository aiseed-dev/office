//! The fields of a form (content controls, ECMA-376 17.5.2) as Euro-Office handles them: a click
//! in a field that shows its hint text selects the hint, the first typed letter replaces it, and
//! a click on a check box or a radio button switches it with the characters the file gives it

use crate::*;
use std::ops::Range;

/// Whether the properties of a content control say it shows its placeholder (`w:showingPlcHdr`,
/// 17.5.2.39; the element is an on/off value)
fn shows_placeholder(pr: &str) -> bool {
    let Some(i) = pr.find("<w:showingPlcHdr") else { return false };
    let tag = &pr[i..i + pr[i..].find('>').unwrap_or(pr.len() - i)];
    !(tag.contains(r#"w:val="0""#) || tag.contains(r#"w:val="false""#) || tag.contains(r#"w:val="off""#))
}

/// The properties without `w:showingPlcHdr`
pub(crate) fn without_placeholder(pr: &str) -> String {
    let Some(i) = pr.find("<w:showingPlcHdr") else { return pr.to_string() };
    let end = pr[i..].find('>').map_or(pr.len(), |e| i + e + 1);
    format!("{}{}", &pr[..i], &pr[end..])
}

/// The characters a check box shows when it is on and when it is off: `w14:checkedState` and
/// `w14:uncheckedState` ([MS-DOCX] 2.6.2.2) of the file; ☑ and ☐ when it states none
pub(crate) fn check_states(pr: Option<&str>) -> (char, char) {
    let get = |name: &str, dflt: char| -> char {
        pr.and_then(|p| {
            let i = p.find(name)?;
            let seg = &p[i..i + p[i..].find('>')?];
            let k = seg.find("w14:val=\"")? + 9;
            let hex = &seg[k..k + seg[k..].find('"')?];
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        })
        .unwrap_or(dflt)
    };
    (get("<w14:checkedState", '☑'), get("<w14:uncheckedState", '☐'))
}

/// The properties with `w14:checked` made `on`
fn with_checked(pr: &str, on: bool) -> String {
    let Some(i) = pr.find("<w14:checked ") else { return pr.to_string() };
    let end = pr[i..].find('>').map_or(pr.len(), |e| i + e + 1);
    format!("{}<w14:checked w14:val=\"{}\"/>{}", &pr[..i], u8::from(on), &pr[end..])
}

impl Writer {
    /// The text of the content control that shows its hint and that the byte `at` is in (or at the
    /// edge of), when there is one in the body
    pub(crate) fn placeholder_range(&self, at: usize) -> Option<Range<usize>> {
        if self.target != Target::Body {
            return None;
        }
        let mut base = 0usize;
        for p in self.doc.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            if at >= base && at <= base + len {
                let mut spans: Vec<(usize, usize, Option<(u32, bool)>)> = Vec::new();
                let mut s = base;
                for r in &p.runs {
                    let e = s + r.text.len();
                    spans.push((s, e, r.fmt.sdt_raw.as_ref().map(|x| (x.uid, shows_placeholder(&x.pr)))));
                    s = e;
                }
                let i = spans.iter().position(|&(s0, e0, k)| matches!(k, Some((_, true))) && at >= s0 && at <= e0 && e0 > s0)?;
                let uid = spans[i].2?.0;
                let (mut a, mut b) = (spans[i].0, spans[i].1);
                for &(s0, _e0, k) in spans[..i].iter().rev() {
                    if k.is_some_and(|k| k.0 == uid) { a = s0 } else { break }
                }
                for &(_s0, e0, k) in &spans[i + 1..] {
                    if k.is_some_and(|k| k.0 == uid) { b = e0 } else { break }
                }
                return Some(a..b);
            }
            base += len + 1;
        }
        None
    }

    /// A click or a move of the caret into a field that shows its hint selects the whole hint, as
    /// Euro-Office does, so that what is typed replaces it
    pub(crate) fn select_placeholder_at(&mut self, at: usize) -> bool {
        if self.view_only || !self.keys_go_to_body() {
            return false;
        }
        let Some(r) = self.placeholder_range(at) else { return false };
        self.ed.move_to(r.start.min(self.ed.text().len()), false);
        self.ed.move_to(r.end.min(self.ed.text().len()), true);
        true
    }

    /// The field of the body that shows its hint at `at` becomes an ordinary field before the
    /// letter that is being typed there goes in: the hint look (grey, style `PlaceholderText`) and
    /// `w:showingPlcHdr` go (the typed letters are not a hint)
    pub(crate) fn consume_placeholder(&mut self, at: usize) {
        let Some(r) = self.placeholder_range(at.min(self.doc.body_text().len())) else { return };
        self.doc.apply_char_format(r, |f| {
            if let Some(raw) = &f.sdt_raw {
                let mut n = (**raw).clone();
                n.pr = without_placeholder(&n.pr);
                f.sdt_raw = Some(std::sync::Arc::new(n));
            }
            if f.style_id.as_deref() == Some("PlaceholderText") {
                f.style_id = None;
            }
            if matches!(f.color.as_deref(), Some("808080") | Some("A6A6A6") | Some("7F7F7F")) {
                f.color = None;
                f.explicit.color = false;
            }
        });
    }

    /// A click at the byte range `hit` (one letter) that is a check box or a radio button of a
    /// field switches it. True when it did
    pub(crate) fn click_toggles_check(&mut self, hit: Range<usize>) -> bool {
        if self.view_only || self.target != Target::Body || !self.keys_go_to_body() {
            return false;
        }
        let Some(range) = self.doc.sdt_range_at(hit.start + 1).filter(|r| r.start <= hit.start && r.end >= hit.end) else { return false };
        let sd = self.doc.char_format_at(range.clone()).sdt.as_deref().cloned();
        let Some(sd) = sd.filter(|s| matches!(s.kind, typeset::SdtKind::Checkbox | typeset::SdtKind::Radio)) else { return false };
        if matches!(self.prot_mode(), Some("readOnly") | Some("comments")) {
            return false;
        }
        self.toggle_check_range(range, sd)
    }

    /// Switches the check box or radio button whose letter is `range`: the letter becomes the
    /// other of the two the file names, and `w14:checked` follows
    pub(crate) fn toggle_check_range(&mut self, range: Range<usize>, sd: typeset::Sdt) -> bool {
        let text = self.ed.text().to_string();
        let Some(old) = text.get(range.clone()).and_then(|t| t.chars().next()) else { return false };
        let fmt = self.doc.char_format_at(range.clone());
        let raw = fmt.sdt_raw.clone();
        let (on_c, off_c) = check_states(raw.as_ref().map(|r| r.pr.as_str()));
        let is_on = old == on_c || (old == '☑' && on_c == '☑') || (raw.is_none() && old == '☑');
        let next = if is_on { off_c } else { on_c };
        let s0 = range.start;
        let e0 = s0 + old.len_utf8();
        self.checkpoint(false);
        self.ed.move_to(s0, false);
        self.ed.move_to(e0, true);
        self.ed.insert(&next.to_string());
        self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        let e1 = s0 + next.len_utf8();
        let kept = raw.map(|r| {
            let mut n = (*r).clone();
            n.pr = with_checked(&n.pr, !is_on);
            std::sync::Arc::new(n)
        });
        let keep_fmt = fmt;
        self.doc.apply_char_format(s0..e1, move |f| {
            *f = keep_fmt.clone();
            f.sdt = Some(Box::new(sd.clone()));
            f.sdt_raw = kept.clone();
        });
        self.ed.move_to(e1, false);
        self.edited_by_button();
        self.status = ui::tf!("checkbox_set", next).into();
        true
    }
}

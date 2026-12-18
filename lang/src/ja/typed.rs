//! The reading of a text typed through an IME. Before a kana string turns into
//! kanji, the IME shows it as marked text; the last all-kana marked text before
//! the commit is what the person meant to read. Excel keeps it as the phonetic
//! guide (`rPh`) of the cell, and so does this.

use super::yomi::{is_kana, is_kanji, kata_to_hira};
use std::ops::Range;

/// Hiragana to katakana (the form `rPh` holds). Anything else stays.
pub fn hira_to_kata(s: &str) -> String {
    s.chars()
        .map(|c| {
            let o = c as u32;
            if (0x3041..=0x3096).contains(&o) {
                char::from_u32(o + 0x60).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

fn all_kana(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_kana)
}

/// What was typed into one cell since the editing began.
#[derive(Debug, Clone, Default)]
pub struct Typed {
    /// The text and reading the cell had when the editing began
    base: Option<(String, String)>,
    /// Committed pieces: the text, and the reading when it is known
    pieces: Vec<(String, Option<String>)>,
    /// The latest all-kana marked text
    kana: Option<String>,
    /// The latest marked text, whatever it is
    marked: Option<String>,
}

impl Typed {
    /// A new editing. `base` is the text of the cell and its reading, if it has one.
    pub fn begin(&mut self, base: Option<(&str, &str)>) {
        *self = Typed::default();
        self.base = base.filter(|(t, r)| !t.is_empty() && !r.is_empty()).map(|(t, r)| (t.to_string(), r.to_string()));
    }

    /// The IME shows `text` as marked text (empty: the marking was cancelled).
    pub fn mark(&mut self, text: &str) {
        if text.is_empty() {
            self.kana = None;
            self.marked = None;
            return;
        }
        if all_kana(text) {
            self.kana = Some(text.to_string());
        }
        self.marked = Some(text.to_string());
    }

    /// The marked text became `text` for good (or, with `None`, stayed as it is).
    pub fn commit(&mut self, text: Option<&str>) {
        let text = match text {
            Some(t) => t.to_string(),
            None => match self.marked.take() {
                Some(m) => m,
                None => return,
            },
        };
        self.marked = None;
        let kana = self.kana.take();
        if text.is_empty() {
            return;
        }
        let reading = match kana {
            Some(k) => Some(k),
            None if !text.chars().any(is_kanji) => Some(text.clone()),
            None => None,
        };
        self.pieces.push((text, reading));
    }

    /// Characters typed or pasted without marking (no IME in between).
    pub fn plain(&mut self, text: &str) {
        self.pieces.push((text.to_string(), if text.chars().any(is_kanji) { None } else { Some(text.to_string()) }));
    }

    /// The reading of `text` in katakana. `None` when no typed reading is needed
    /// (the text has no kanji) or when some kanji have no known reading.
    pub fn reading_of(&self, text: &str) -> Option<String> {
        if !text.chars().any(is_kanji) {
            return None;
        }
        let mut used: Vec<(Range<usize>, String)> = Vec::new();
        let base = self.base.iter().map(|(t, r)| (t.as_str(), Some(r.as_str())));
        let pieces = self.pieces.iter().map(|(t, r)| (t.as_str(), r.as_deref()));
        for (t, r) in base.chain(pieces) {
            let Some(r) = r else { continue };
            // The first place of the piece that no earlier piece holds
            let mut from = 0;
            while let Some(i) = text[from..].find(t) {
                let a = from + i;
                let b = a + t.len();
                if used.iter().all(|(u, _)| b <= u.start || a >= u.end) {
                    used.push((a..b, r.to_string()));
                    break;
                }
                from = a + text[a..].chars().next().map_or(1, |c| c.len_utf8());
            }
        }
        used.sort_by_key(|(u, _)| u.start);
        let mut out = String::new();
        let mut at = 0;
        for (u, r) in &used {
            let gap = &text[at..u.start];
            if gap.chars().any(is_kanji) {
                return None;
            }
            out.push_str(gap);
            out.push_str(r);
            at = u.end;
        }
        let gap = &text[at..];
        if gap.chars().any(is_kanji) {
            return None;
        }
        out.push_str(gap);
        let out = hira_to_kata(&out);
        if kata_to_hira(&out) == kata_to_hira(text) {
            return None;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_converted_name_keeps_the_kana_typed() {
        let mut t = Typed::default();
        t.begin(None);
        for m in ["さ", "さい", "さいと", "さいとう", "斎藤"] {
            t.mark(m);
        }
        t.commit(Some("斎藤"));
        assert_eq!(t.reading_of("斎藤").as_deref(), Some("サイトウ"));
    }

    #[test]
    fn kana_and_ascii_around_the_kanji_read_as_themselves() {
        let mut t = Typed::default();
        t.begin(None);
        t.plain("No.");
        t.mark("さいとう");
        t.mark("斎藤");
        t.commit(Some("斎藤"));
        t.mark("さん");
        t.commit(None);
        assert_eq!(t.reading_of("No.斎藤さん").as_deref(), Some("No.サイトウサン"));
    }

    #[test]
    fn text_without_kanji_needs_no_reading() {
        let mut t = Typed::default();
        t.begin(None);
        t.mark("さいとう");
        t.commit(Some("さいとう"));
        assert_eq!(t.reading_of("さいとう"), None);
    }

    #[test]
    fn a_pasted_kanji_has_no_typed_reading() {
        let mut t = Typed::default();
        t.begin(None);
        t.mark("さいとう");
        t.mark("斎藤");
        t.commit(Some("斎藤"));
        // Another text of the cell has kanji that nobody typed
        assert_eq!(t.reading_of("斎藤渡辺"), None);
        assert_eq!(t.reading_of("渡辺"), None);
    }

    #[test]
    fn the_reading_the_cell_had_stays_while_its_text_stays() {
        let mut t = Typed::default();
        t.begin(Some(("斎藤", "サイトウ")));
        t.mark("さん");
        t.commit(Some("さん"));
        assert_eq!(t.reading_of("斎藤さん").as_deref(), Some("サイトウサン"));
        // The kanji were taken out: the old reading goes
        assert_eq!(t.reading_of("渡辺さん"), None);
    }

    #[test]
    fn a_cancelled_marking_forgets_the_kana() {
        let mut t = Typed::default();
        t.begin(None);
        t.mark("さい");
        t.mark("");
        t.mark("斎");
        t.commit(Some("斎"));
        assert_eq!(t.reading_of("斎"), None);
    }

    #[test]
    fn two_names_in_a_cell() {
        let mut t = Typed::default();
        t.begin(None);
        for (k, s) in [("さいとう", "斎藤"), ("わたなべ", "渡辺")] {
            t.mark(k);
            t.mark(s);
            t.commit(Some(s));
        }
        assert_eq!(t.reading_of("斎藤渡辺").as_deref(), Some("サイトウワタナベ"));
    }
}

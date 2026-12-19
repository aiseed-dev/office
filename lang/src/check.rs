//! The entry of proofreading: one window that sends each language to the right tool.
//!
//! It is also a stand-alone tool (the `office-spell` command), so anybody can
//! bundle it and use it on their own computer.
//!
//! | Text | What a mistake looks like | Tool |
//! |---|---|---|
//! | English | A spelling mistake is a word that is not in the dictionary (`recieve`) | Dictionary |
//! | Japanese | Notation variants, repeated expressions and okurigana | Lists and rules |
//!
//! A text that mixes both gets both checks (English words in a Japanese text
//! are common).
//!
//! A check that could not run must never be reported as "no findings". What
//! could not be checked is carried back in `Report::skipped`.

use crate::ja::yomi::{self, Yomi};
use crate::ja::{conversion, grammar, kokuyo, morph, notation, okurigana, variants, wording};
use crate::spell::{self, Dictionary};

/// The kind of a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A word that is not in the dictionary. It may be a proper noun or a mistake
    UnknownWord,
    /// Notation variants
    Notation,
    /// Okurigana
    Okurigana,
    /// Repeated expressions and the like
    Wording,
    /// A word that the notice on official documents asks to write in kana
    Kokuyo,
    /// Grammar: a ra-dropped verb, a particle written twice
    Grammar,
    /// A homophone that may have been converted wrongly (以外/意外)
    Conversion,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::UnknownWord => "未知語",
            Kind::Notation => "表記ゆれ",
            Kind::Okurigana => "送り仮名",
            Kind::Wording => "言い回し",
            Kind::Kokuyo => "公用文",
            Kind::Grammar => "文法",
            Kind::Conversion => "変換の確認",
        }
    }
}

impl Kind {
    /// The kinds the panel lists, in the order of the panel.
    pub const ALL: [Kind; 7] =
        [Kind::UnknownWord, Kind::Notation, Kind::Okurigana, Kind::Wording, Kind::Kokuyo, Kind::Grammar, Kind::Conversion];

    /// The name that settings and the command line use for the kind.
    pub fn key(self) -> &'static str {
        match self {
            Kind::UnknownWord => "unknown",
            Kind::Notation => "notation",
            Kind::Okurigana => "okurigana",
            Kind::Wording => "wording",
            Kind::Kokuyo => "kokuyo",
            Kind::Grammar => "grammar",
            Kind::Conversion => "conversion",
        }
    }

    pub fn from_key(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == s)
    }

    /// Whether the kind is switched on before the user chooses. A kind that was
    /// measured to misfire on real documents starts switched off.
    pub fn default_on(self) -> bool {
        !matches!(self, Kind::Conversion)
    }
}

/// Which tool made the finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Dictionary,
}

/// One finding. **The order of `candidates` has a meaning. Nothing is asserted.**
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub kind: Kind,
    pub source: Source,
    /// The matching string in the text
    pub found: String,
    /// The character position in the text (None if unknown)
    pub at: Option<usize>,
    /// Candidates to fix or read with, best first.
    /// For notation variants these are not "the right form" but "another way
    /// the same document writes it". Neither is said to be correct
    pub candidates: Vec<String>,
}

/// The result of a check. **It always carries what could not be checked.**
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// What could not be checked, with the reason. If not empty, do not say "no findings"
    pub skipped: Vec<String>,
}

impl Report {
    /// Whether "no findings" may be said. It may not if a part could not be checked.
    pub fn may_say_clean(&self) -> bool {
        self.findings.is_empty() && self.skipped.is_empty()
    }

    /// The one line for the screen or the terminal.
    pub fn summary(&self) -> String {
        match (self.findings.len(), self.skipped.len()) {
            (0, 0) => "指摘はありません".into(),
            (n, 0) => format!("{n} 件の指摘"),
            (0, _) => format!("検査できませんでした — {}", self.skipped.join(" / ")),
            (n, _) => format!("{n} 件の指摘(ただし {})", self.skipped.join(" / ")),
        }
    }
}

/// The tools of proofreading. The dictionary is loaded once at start.
pub struct Checker {
    pub dict: Option<Dictionary>,
    pub dict_problem: Option<String>,
    /// The reading dictionary for the Japanese rules that need a part of
    /// speech. `None` uses the installed one (`yomi::global`) if `yomi_global`
    pub yomi: Option<&'static Yomi>,
    pub yomi_global: bool,
    /// The kinds the user switched off
    pub off: Vec<Kind>,
}

impl Default for Checker {
    fn default() -> Self {
        let (dict, dict_problem) = match Dictionary::load_default() {
            Ok(d) => (Some(d), None),
            Err(e) => (None, Some(e)),
        };
        let off = Kind::ALL.into_iter().filter(|k| !k.default_on()).collect();
        Self { dict, dict_problem, yomi: None, yomi_global: true, off }
    }
}

impl Checker {
    /// Whether the kind is switched on.
    pub fn is_on(&self, k: Kind) -> bool {
        !self.off.contains(&k)
    }

    /// Switches a kind on or off.
    pub fn set_on(&mut self, k: Kind, on: bool) {
        self.off.retain(|x| *x != k);
        if !on {
            self.off.push(k);
        }
    }

    /// The name of the setting that keeps the kinds the user switched off.
    pub const SETTING: &'static str = "proofread_off";

    /// Reads the setting: a comma separated list of kind keys, `none` for no kind
    /// switched off. `None` (never set) keeps the kinds that start switched off.
    pub fn set_off_from_setting(&mut self, value: Option<&str>) {
        if let Some(v) = value {
            self.off = v.split(',').filter_map(|k| Kind::from_key(k.trim())).collect();
        }
    }

    /// The value to keep in the setting.
    pub fn off_setting(&self) -> String {
        if self.off.is_empty() {
            "none".to_string()
        } else {
            self.off.iter().map(|k| k.key()).collect::<Vec<_>>().join(",")
        }
    }

    fn reading_dictionary(&self) -> Option<&'static Yomi> {
        self.yomi.or_else(|| if self.yomi_global { yomi::global() } else { None })
    }

    /// Checks the text. Each language gets its tool, and a mixed text gets both.
    pub fn check(&self, text: &str) -> Report {
        let mut r = Report::default();
        if text.trim().is_empty() {
            return r;
        }
        let lang = spell::lang_of(text);

        // English: a word that is not in the dictionary is not always a mistake
        // (`Bennet`, `Bingley` and `Radeon` are correct), so it is reported as an unknown word.
        match (&self.dict, &self.dict_problem) {
            (Some(d), _) => {
                for m in d.check(text) {
                    r.findings.push(Finding {
                        kind: Kind::UnknownWord,
                        source: Source::Dictionary,
                        found: m.word,
                        at: Some(m.at),
                        candidates: m.suggestions,
                    });
                }
            }
            // Never pass silently when the dictionary is missing
            (None, Some(e)) => r.skipped.push(format!("英語の綴り({e})")),
            (None, None) => {}
        }

        if lang == spell::Lang::Japanese {
            let y = self.reading_dictionary();
            // Notation variants are found from the document alone. With the reading
            // dictionary a pair that is read differently (置換/置き換え) is dropped
            r.findings.extend(notation::findings_with(text, y));
            // Repeated expressions come from a finite list. They are not called
            // mistakes; a rewording is offered
            r.findings.extend(wording::findings(text));
            // Okurigana follows the Cabinet notice. An allowed form is not a mistake
            r.findings.extend(okurigana::findings(text));
            match y {
                Some(y) if y.has_pos() => {
                    if let Some(toks) = morph::tokens(y, text) {
                        if self.is_on(Kind::Kokuyo) {
                            r.findings.extend(kokuyo::findings(&toks));
                        }
                        // The same word in kanji here and in kana there. A word that the
                        // shape check or the kana check points at already is left out
                        if self.is_on(Kind::Notation) {
                            let taken: Vec<(usize, usize)> = r
                                .findings
                                .iter()
                                .filter(|f| matches!(f.kind, Kind::Notation | Kind::Kokuyo))
                                .filter_map(|f| f.at.map(|a| (a, a + f.found.chars().count())))
                                .collect();
                            r.findings.extend(variants::findings(&toks, &taken));
                        }
                        if self.is_on(Kind::Conversion) {
                            r.findings.extend(conversion::findings(y, &toks));
                        }
                        if self.is_on(Kind::Grammar) {
                            r.findings.extend(grammar::findings(y, &toks));
                        }
                    }
                }
                Some(_) => r.skipped.push("日本語の品詞(読みの辞書が古い形です。入れ直してください)".into()),
                None => r.skipped.push("日本語の仮名書き・文法(読みの辞書が入っていません)".into()),
            }
        }
        r.findings.retain(|f| self.is_on(f.kind));

        r.findings.sort_by_key(|f| f.at.unwrap_or(usize::MAX));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker_with_dict() -> Checker {
        Checker {
            dict: Some(Dictionary::from_list("the\nreceive\ndocument\nis\nhere\n")),
            dict_problem: None,
            yomi: Some(crate::ja::morph::tests::dict()),
            yomi_global: false,
            off: Vec::new(),
        }
    }

    #[test]
    fn dict_narrows_candidates() {
        let c = checker_with_dict();
        let r = c.check("the documnt is here");
        assert_eq!(r.findings.len(), 1, "{:?}", r.findings);
        assert_eq!(r.findings[0].found, "documnt");
        assert!(r.findings[0].candidates.contains(&"document".to_string()));
    }

    #[test]
    fn unknown_word_is_not_called_a_mistake() {
        // A word that is not in the dictionary is not always a mistake
        let c = checker_with_dict();
        let r = c.check("the documnt is here");
        assert_eq!(r.findings[0].kind, Kind::UnknownWord);
        assert_eq!(r.findings[0].source, Source::Dictionary);
        assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    }

    #[test]
    fn variants_found_from_the_document() {
        let c = checker_with_dict();
        let r = c.check("お問合せは下記まで。問い合わせを受け付けます。");
        let n: Vec<&Finding> = r.findings.iter().filter(|f| f.kind == Kind::Notation).collect();
        assert_eq!(n.len(), 2, "{:?}", r.findings);
        assert!(n.iter().all(|f| f.source == Source::Dictionary), "{n:?}");
        // Neither is said to be correct. Each points to the other
        assert_eq!(n[0].found, "問合せ");
        assert_eq!(n[0].candidates, vec!["問い合わせ".to_string()]);
    }

    #[test]
    fn consistent_japanese_has_no_findings() {
        let c = checker_with_dict();
        let r = c.check("問い合わせを受け付けます。");
        assert!(r.findings.is_empty(), "{:?}", r.findings);
        assert!(r.may_say_clean());
    }

    #[test]
    fn mixed_text_runs_both() {
        let c = checker_with_dict();
        let r = c.check("Radeon の documnt を確認する。お問合せと問い合わせ。");
        assert!(r.findings.iter().any(|f| f.found == "documnt"), "{:?}", r.findings);
        assert!(r.findings.iter().any(|f| f.kind == Kind::Notation), "{:?}", r.findings);
    }

    #[test]
    fn clean_english_may_report_none() {
        let c = checker_with_dict();
        let r = c.check("the document is here");
        assert!(r.may_say_clean());
        assert_eq!(r.summary(), "指摘はありません");
    }

    #[test]
    fn missing_dict_is_reported() {
        let c = Checker { dict: None, dict_problem: Some("辞書が見つかりません".into()), yomi: None, yomi_global: false, off: Vec::new() };
        let r = c.check("the documnt");
        assert!(!r.may_say_clean(), "no findings was claimed without a dictionary");
        assert!(r.skipped.iter().any(|s| s.contains("英語")), "{:?}", r.skipped);
    }

    #[test]
    fn the_kinds_switched_off_are_kept_in_a_setting() {
        let mut c = checker_with_dict();
        c.set_off_from_setting(None);
        assert!(c.off.is_empty(), "never set keeps what the checker was made with");
        c.set_on(Kind::Kokuyo, false);
        assert_eq!(c.off_setting(), "kokuyo");
        let mut d = checker_with_dict();
        d.set_off_from_setting(Some(&c.off_setting()));
        assert!(!d.is_on(Kind::Kokuyo) && d.is_on(Kind::Grammar));
        d.set_off_from_setting(Some("none"));
        assert_eq!(d.off_setting(), "none");
    }

    #[test]
    fn a_kind_switched_off_gives_no_findings() {
        let mut c = checker_with_dict();
        assert!(c.check("提出する事").findings.iter().any(|f| f.kind == Kind::Kokuyo));
        c.set_on(Kind::Kokuyo, false);
        assert!(c.check("提出する事").findings.iter().all(|f| f.kind != Kind::Kokuyo));
    }

    #[test]
    fn empty_text_does_nothing() {
        let c = checker_with_dict();
        let r = c.check("   \n  ");
        assert!(r.may_say_clean());
    }

    #[test]
    fn hits_in_text_order() {
        let c = checker_with_dict();
        let r = c.check("documnt and anothr");
        let ats: Vec<usize> = r.findings.iter().filter_map(|f| f.at).collect();
        assert!(ats.windows(2).all(|w| w[0] <= w[1]), "not in order: {ats:?}");
    }
}

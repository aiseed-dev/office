//! Latin script languages (English, German, French…): the side that a dictionary can solve.
//!
//! A spelling mistake such as `recieve` is a word that is not in the dictionary,
//! so a dictionary lookup finds it. A word that is not in the dictionary is not
//! always a mistake (`Bennet` and `Radeon` are correct), so it is reported as an
//! unknown word and not as a mistake. Measured:
//!
//! ```text
//! Pride and Prejudice  123,688 words -> 312 kinds not in the dictionary (0.25%)
//! Technical text         2,114 words ->  74 kinds not in the dictionary (3.50%)
//! ```
//!
//! There are no reading notes, because the spelling is the reading in English.

use crate::Language;

pub struct Latin;

impl Language for Latin {
    fn tag(&self) -> &'static str {
        "en"
    }

    fn name(&self) -> &'static str {
        "English"
    }

    /// **足りる。** 誤りは辞書に無い語になる
    fn dictionary_suffices(&self) -> bool {
        true
    }

    fn detect(&self, text: &str) -> bool {
        text.chars().any(|c| c.is_ascii_alphabetic())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin_letters_match() {
        assert!(Latin.detect("This is English."));
        assert!(!Latin.detect("これは日本語"));
        assert!(!Latin.detect("123 456"));
    }

    #[test]
    fn no_reading_notes() {
        assert!(Latin.reading_targets("anything").is_empty());
    }
}

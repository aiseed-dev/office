//! The furigana suggestion: a word and its possible readings in order. The
//! suggestions come from the MeCab dictionary (`super::dict`).

/// A suggestion. The order matters: the first reading is the first choice.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub base: String,
    pub at: usize,
    pub readings: Vec<String>,
}

//! The arguments of a function as single values
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Args<'a>(pub(super) &'a [Value]);

impl Args<'_> {
    /// Argument `i` as a number; 0 when it is left out
    pub(super) fn num(self, i: usize) -> f64 {
        self.or(i, 0.0)
    }

    pub(super) fn or(self, i: usize, left_out: f64) -> f64 {
        self.0.get(i).map_or(left_out, |v| v.as_number())
    }

    pub(super) fn flag(self, i: usize, left_out: bool) -> bool {
        self.0.get(i).map_or(left_out, |v| v.as_number() != 0.0)
    }

    /// Whether the cumulative probability is asked for, not the density
    pub(super) fn cumulative(self, i: usize) -> bool {
        self.flag(i, true)
    }

    /// Argument `i` as text; empty when it is left out
    pub(super) fn text(self, i: usize) -> String {
        self.text_or(i, "")
    }

    pub(super) fn text_or(self, i: usize, left_out: &str) -> String {
        self.0.get(i).map_or_else(|| left_out.into(), |v| v.display())
    }

    pub(super) fn chars(self, i: usize) -> Vec<char> {
        self.text(i).chars().collect()
    }

    pub(super) fn has(self, i: usize) -> bool {
        self.0.len() > i
    }

    pub(super) fn value(self, i: usize) -> Value {
        self.0.get(i).cloned().unwrap_or(Value::Empty)
    }
}

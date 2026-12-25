//! sheet: exchanging spreadsheet files. Independent of the UI.
//!
//! This crate reads and writes xlsx and reads ods (2026-08-26, DESIGN
//! "エンジンは3つに分ける"; ods added 2026-10-02, "決め: ODF を先にする").
//! The cell model, formula calculation and `.adoc` live in `typeset`, and
//! this crate does not re-export them, so it never looks as if a file format
//! owned the model.
//!
//! - [`xlsx`] reading and writing xlsx (`styles.xml` and `theme1.xml` included)
//! - [`ods`] reading ods
//! - [`xls`] reading the old Excel workbooks (xls, Excel 97 to 2003)
//!
//! Macros are not implemented, by design: a document never carries code with
//! the right to run, so "opening is running" does not exist as a way in
//! (the same idea as aiseed-migration-kit DESIGN.md §5).

/// Shared by the readers and writers of odt and ods
pub mod odf;
pub mod ods;
pub mod xls;
pub mod xlsx;
mod zipguard;
pub use zipguard::{zip_guard, zip_guard_with};

#[cfg(test)]
mod tests_macros;
#[cfg(test)]
mod tests_damaged;

//! What ODF text documents and spreadsheets have in common: the tree of a part, and the forms, the
//! dashes and the ends of drawn shapes. The `odt` crate and [`crate::ods`] read and write with it

pub mod dash;
pub mod ends;
pub mod geometry;
pub mod xml;

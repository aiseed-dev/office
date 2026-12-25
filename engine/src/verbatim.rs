//! **A paragraph or a table of a docx that was not edited is written as it was read**
//! (ECMA-376 17.3.1.22 `w:p`, 17.4.38 `w:tbl`). The reader keeps the bytes of each of them
//! together with a fingerprint of what it made of them; a save compares the fingerprint with
//! the model of the moment and, when they agree, writes the bytes again instead of writing the
//! model (which would put its own attribute order, drop empty elements, and turn `false` into
//! `0`). The fingerprint does not look at the bytes, so an edit of any field the model holds
//! (the text, a property, a mark, a control around the paragraph) makes the model write the paragraph.
use crate::{Block, Paragraph, Table};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The bytes of one element of the file, the package they came from and the fingerprint of
/// the model made from them
#[derive(Clone)]
pub struct SrcXml {
    pub raw: Arc<str>,
    /// A hash of the `word/document.xml` of the package. Bytes that came from another file
    /// (a paragraph pasted from another document) name relationships this package does not have
    pub pkg: u64,
    /// Set when the document has been read completely ([`seal`]); 0 until then
    pub fp: u64,
}

/// Equality of models does not look at where they came from
impl PartialEq for SrcXml {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Shown as a constant, so that the fingerprint of a model does not depend on it
impl std::fmt::Debug for SrcXml {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SrcXml")
    }
}

/// A fixed hash (the standard hasher without a random seed)
pub fn hash_of(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// What is not stable in the text of a model (the order of a hash map) is put in order
fn normalise(p: &mut Paragraph, extra: &mut String) {
    let mut v: Vec<(String, usize)> = std::mem::take(&mut p.anchor_offs).into_iter().collect();
    v.sort();
    extra.push_str(&format!("{v:?}"));
}

impl Paragraph {
    /// A hash of everything the model holds about the paragraph (and the table it holds)
    pub fn fingerprint(&self) -> u64 {
        let mut q = self.clone();
        q.src = None;
        let mut extra = String::new();
        normalise(&mut q, &mut extra);
        if let Some(t) = q.nested.as_deref_mut() {
            t.for_each_paragraph_mut(&mut |p| normalise(p, &mut extra));
        }
        hash_of(&format!("{q:?}{extra}"))
    }

    /// The bytes the paragraph was read from, when the model is still what they made
    pub fn verbatim(&self, pkg: u64) -> Option<&str> {
        let s = self.src.as_ref()?;
        (s.fp != 0 && s.pkg == pkg && s.fp == self.fingerprint()).then_some(&*s.raw)
    }
}

impl Table {
    pub fn fingerprint(&self) -> u64 {
        let mut q = self.clone();
        q.src = None;
        let mut extra = String::new();
        q.for_each_paragraph_mut(&mut |p| normalise(p, &mut extra));
        hash_of(&format!("{q:?}{extra}"))
    }

    pub fn verbatim(&self, pkg: u64) -> Option<&str> {
        let s = self.src.as_ref()?;
        (s.fp != 0 && s.pkg == pkg && s.fp == self.fingerprint()).then_some(&*s.raw)
    }
}

/// The document has been read: the fingerprints are taken of what the model is now
pub fn seal(blocks: &mut [Block]) {
    fn seal_table(t: &mut Table) {
        // the paragraphs of the cells first (they are what a table that was edited writes)
        for c in t.rows.iter_mut().flatten() {
            for p in c.paragraphs.iter_mut() {
                seal_para(p);
            }
        }
        if let Some(s) = t.src.take() {
            let fp = t.fingerprint();
            t.src = Some(SrcXml { fp, ..s });
        }
    }
    fn seal_para(p: &mut Paragraph) {
        if let Some(t) = p.nested.as_deref_mut() {
            seal_table(t);
        }
        if let Some(s) = p.src.take() {
            let fp = p.fingerprint();
            p.src = Some(SrcXml { fp, ..s });
        }
    }
    for b in blocks {
        match b {
            Block::Para(p) => seal_para(p),
            Block::Table(t) => seal_table(t),
        }
    }
}

/// The bytes of the odt package a document was read from. A save keeps what was not edited
/// from them (`odt::write`)
#[derive(Clone)]
pub struct OdfPackage(pub Arc<Vec<u8>>);

/// Equality of models does not look at where they came from
impl PartialEq for OdfPackage {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The bytes are not printed
impl std::fmt::Debug for OdfPackage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OdfPackage")
    }
}

//! **Source keeping** for text formats (Markdown, AsciiDoc): a file that is read and written
//! again must not change where its content did not change.
//!
//! When a text file is read, the reader keeps, for each top-level block, the original source
//! text of the block (with the blank lines after it) and a hash of the model blocks it made.
//! When the document is written, the model blocks are matched against the hashes. A block
//! that is still equal to what was read is written as its original text. Only a changed, new
//! or moved block is written by the generator of the format.

use crate::doc::{Block, Document};
use std::hash::{Hash, Hasher};

/// The source text of one top-level block of the file
#[derive(Debug, Clone, PartialEq)]
pub struct Seg {
    /// The index of its first model block, in the list as it was read
    pub first: usize,
    /// How many model blocks it made
    pub count: usize,
    /// The original text, from its first line to the line before the next block
    pub text: String,
    /// Lines of the span that the reader took out as definitions (link references): they are
    /// written at the end when the text of the block is not used
    pub defs: String,
    /// The units of a table or a list ([`crate::keep_fine`])
    pub fine: Option<crate::keep_fine::Fine>,
    /// The text after it that made no block (an anchor at the end of the file, a comment), and
    /// the reference definitions in that text. It stays when the block is changed
    pub after: String,
    pub after_defs: String,
}

/// A footnote of a Markdown file as it was read
#[derive(Debug, Clone, PartialEq)]
pub struct NoteKeep {
    /// The id of the note in the document
    pub id: String,
    pub label: String,
    /// What [`crate::doc::Footnote::paragraphs`] was
    pub hash: u64,
    /// The lines of its definition (`[^label]: …`)
    pub text: String,
}

/// What a document read from a text file keeps
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceKeep {
    /// The text before the first block (front matter, a header)
    pub head: String,
    /// A hash of the document parts that `head` is written from
    pub head_hash: u64,
    /// How many model blocks at the start belong to `head` (the title paragraph of an AsciiDoc
    /// file). They are not in `segs` and `hashes`
    pub lead: usize,
    pub segs: Vec<Seg>,
    /// The hash of every model block as it was read
    pub hashes: Vec<u64>,
    /// The file used CRLF line ends: text made by the generator gets them too
    pub crlf: bool,
    /// The format of the file. The text that was kept is written back only to a file of the same
    /// format: a document read from Markdown and saved as AsciiDoc is written anew
    pub from: Option<crate::keep_fine::Dialect>,
    /// In a file of several documents: what stands between this one and the one before
    pub before: Option<String>,
    /// The footnotes (Markdown)
    pub notes: Vec<NoteKeep>,
    /// The format the units of the segments were cut for
    pub dialect: Option<crate::keep_fine::Dialect>,
}

/// One piece of the file to write
#[derive(Debug, PartialEq)]
pub enum Part {
    /// The original text of the segment with this index
    Kept(usize),
    /// The model blocks `from..to` are written by the generator
    Gen(usize, usize),
    /// The model blocks `from..to` are written with the units of the segment that have not
    /// changed as they were read: (segment, from, to)
    Fine(usize, usize, usize),
    /// The model block `j` is a paragraph that stands for the paragraph of the segment `k`: it
    /// is written with the line breaks of the source: (segment, block)
    Reflow(usize, usize),
    /// The model blocks `from..to` go with the segment: every line that did not change is
    /// written as it was read ([`crate::keep_lines`]): (segment, from, to)
    Lines(usize, usize, usize),
}

/// A hash of a model block. The `Debug` text holds every field the model has.
pub fn hash_block(b: &Block) -> u64 {
    struct H(std::collections::hash_map::DefaultHasher);
    impl std::fmt::Write for H {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write(s.as_bytes());
            Ok(())
        }
    }
    let mut h = H(std::collections::hash_map::DefaultHasher::new());
    let _ = std::fmt::write(&mut h, format_args!("{b:?}"));
    h.0.finish()
}

pub fn hash_text(parts: &[&str]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in parts {
        p.hash(&mut h);
    }
    h.finish()
}

pub fn hashes(blocks: &[Block]) -> Vec<u64> {
    blocks.iter().map(hash_block).collect()
}

/// The byte offsets of the line starts of `src`, with the line ends `\n`, `\r\n` and `\r`
/// (the same lines the readers see). The last entry is `src.len()`.
pub fn line_starts(src: &str) -> Vec<usize> {
    let b = src.as_bytes();
    let mut v = vec![0];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\n' => v.push(i + 1),
            b'\r' => {
                if b.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                v.push(i + 1);
            }
            _ => {}
        }
        i += 1;
    }
    if *v.last().unwrap() != src.len() {
        v.push(src.len());
    }
    v
}

/// The generator's text (`\` before a line end is a line break) with the line breaks of the source
fn with_breaks(old: &str, g: &str) -> String {
    let tag = old.find("<br").and_then(|i| old[i..].find('>').map(|e| &old[i..=i + e]));
    let old_lines = || old.lines().map(|l| l.trim_end_matches('\r'));
    let mark = match tag {
        _ if !g.contains("\\\n") || old_lines().any(|l| l.ends_with('\\')) => return g.to_string(),
        Some(t) if t.len() <= 6 => t,
        _ if old_lines().any(|l| l.ends_with("  ")) => "  ",
        _ => return g.to_string(),
    };
    let mut out = String::new();
    for l in g.split_inclusive('\n') {
        let body = l.trim_end_matches('\n');
        match body.strip_suffix('\\') {
            Some(b) if l.len() > body.len() && b.bytes().rev().take_while(|c| *c == b'\\').count() % 2 == 0 => {
                out.push_str(b);
                out.push_str(mark);
                out.push('\n');
            }
            _ => out.push_str(l),
        }
    }
    out
}

/// A paragraph of plain text: the text it is written from has no line of markup in front
fn plain_paragraph(b: &Block) -> bool {
    use crate::doc::{ListKind, ParaStyle};
    matches!(b, Block::Para(p) if p.style == ParaStyle::Body && p.list == ListKind::None && p.indent == 0
        && p.style_id.is_none() && p.bookmarks.is_empty() && !p.page_break_before && p.sect.is_none()
        && p.images.is_empty() && p.images_new.is_empty() && p.raw_adoc.is_none() && p.comments.is_empty()
        && p.runs.iter().any(|r| !r.text.is_empty()))
}

impl SourceKeep {
    /// The text of a changed paragraph, with the line breaks of the paragraph of the segment `k`
    /// it was read from. `g` is the text of the generator. None when the generator's text is
    /// to be used.
    fn reflow_paragraph(&self, k: usize, g: &str, new: &[Block], verify: &mut dyn FnMut(&str, &str, &[Block]) -> bool) -> Option<String> {
        let old = &self.segs[k].text;
        let old_end = old.trim_end_matches(['\n', '\r', ' ', '\t']).len();
        let tail = &old[old_end..];
        let gb = g.trim_end_matches(['\n', '\r', ' ', '\t']);
        if gb.is_empty() || gb.lines().any(|l| l.trim().is_empty()) {
            return None;
        }
        let eol = if self.crlf { "\r\n" } else { "\n" };
        let mut check = |body: &str| verify(&format!("{body}\n"), g, new);
        let body = crate::keep_reflow::reflow_unit(&old[..old_end], gb, true, &mut check).or_else(|| crate::keep_reflow::reflow_unit(&old[..old_end], gb, false, &mut check))?;
        let body = if self.crlf { body.replace('\n', "\r\n") } else { body };
        let tail = if tail.is_empty() { eol } else { tail };
        Some(format!("{body}{tail}"))
    }

    /// The reference definitions of the file, as they stand in it
    pub fn definitions(&self) -> String {
        self.segs.iter().flat_map(|s| [s.defs.as_str(), s.after_defs.as_str()]).collect()
    }

    /// The generator's text with its links in the form the source `old` has them: `[text](url)`
    /// becomes `[text][label]` or `[label]` where `old` has the label of a definition for the url
    pub(crate) fn with_references(&self, old: &str, g: &str) -> String {
        if self.from != Some(crate::keep_fine::Dialect::Md) {
            return g.to_string();
        }
        let g = with_breaks(old, g);
        let g = g.as_str();
        if !g.contains("](") {
            return g.to_string();
        }
        let defs = self.definitions();
        let refs: Vec<(String, String)> = defs.lines().filter_map(crate::md::ref_definition).collect();
        if refs.is_empty() {
            return g.to_string();
        }
        let old = old.to_lowercase();
        let mut out = String::new();
        // The places in `out` of the brackets that are open
        let mut open: Vec<usize> = Vec::new();
        let mut rest = g;
        while let Some(c) = rest.chars().next() {
            let mut n = c.len_utf8();
            match c {
                '\\' => n += rest[n..].chars().next().map_or(0, char::len_utf8),
                '[' => open.push(out.len()),
                ']' => {
                    let at = open.pop();
                    if let (Some(at), Some(dest)) = (at, rest.strip_prefix("](")) {
                        let end = if dest.starts_with('<') { dest.find(">)").map(|e| e + 1) } else { dest.find(')') };
                        if let Some(e) = end {
                            let url = dest[..e].trim_start_matches('<').trim_end_matches('>');
                            let text = out[at + 1..].to_lowercase();
                            let mut labels = refs.iter().filter(|(l, u)| u == url && old.contains(&format!("[{l}]"))).map(|(l, _)| l);
                            let pair = labels.clone().find(|l| **l != text && old.contains(&format!("[{text}][{l}]")));
                            let own = labels.clone().find(|l| **l == text && pair.is_none());
                            let next = dest[e + 1..].chars().next();
                            if own.is_some() && !matches!(next, Some('(' | '[' | ':')) {
                                out.push_str(if old.contains(&format!("[{text}][]")) { "][]" } else { "]" });
                                rest = &dest[e + 1..];
                                continue;
                            }
                            if let Some(l) = pair.or(own).or_else(|| labels.next()) {
                                // The label as the definition writes it
                                let name = defs.lines().filter_map(|d| d.trim().strip_prefix('[')?.split_once("]:").map(|x| x.0)).find(|n| n.to_lowercase() == *l).unwrap_or(l);
                                out.push_str(&format!("][{name}]"));
                                rest = &dest[e + 1..];
                                continue;
                            }
                        }
                    }
                }
                _ => {}
            }
            out.push_str(&rest[..n]);
            rest = &rest[n..];
        }
        out
    }

    /// The text of a paragraph of the source near the part `at` that shows how the source breaks
    /// its lines
    fn sample_near(&self, parts: &[Part], at: usize) -> Option<&str> {
        let one = |i: Option<usize>| -> Option<&str> {
            match parts.get(i?)? {
                Part::Kept(k) => {
                    let s = &self.segs[*k];
                    (s.count == 1 && s.defs.is_empty() && crate::keep_reflow::shows_breaks(&s.text)).then_some(s.text.as_str())
                }
                _ => None,
            }
        };
        (1..=6).find_map(|d| one(at.checked_sub(d)).or_else(|| one(Some(at + d))))
    }

    /// Builds the keep of a document just read. `spans` holds, for each top-level source block,
    /// the model blocks it made and its source text, in order.
    pub fn new(
        head: String,
        head_hash: u64,
        lead: usize,
        doc: &Document,
        spans: Vec<(usize, String, String)>,
        crlf: bool,
        from: crate::keep_fine::Dialect,
    ) -> SourceKeep {
        let hashes = hashes(&doc.blocks[lead.min(doc.blocks.len())..]);
        let mut segs: Vec<Seg> = Vec::new();
        let mut first = 0;
        let mut head = head;
        for (count, text, defs) in spans {
            if count == 0 {
                // Text that made no block goes with the block before it
                match segs.last_mut() {
                    Some(s) => {
                        s.after.push_str(&text);
                        s.after_defs.push_str(&defs);
                    }
                    None => head.push_str(&text),
                }
                continue;
            }
            segs.push(Seg { first, count, text, defs, fine: None, after: String::new(), after_defs: String::new() });
            first += count;
        }
        SourceKeep { head, head_hash, lead, segs, hashes, crlf, from: Some(from), before: None, notes: Vec::new(), dialect: None }
    }

    /// Re-takes the hashes of the blocks: the document was changed on opening (pictures filled in)
    pub fn reseal(&mut self, blocks: &[Block]) {
        let blocks = &blocks[self.lead.min(blocks.len())..];
        if self.hashes.len() == blocks.len() {
            self.hashes = hashes(blocks);
        }
    }

    /// The document still has the shape the keep was made for (a title paragraph, or none)
    pub fn lead_ok(&self, doc: &Document) -> bool {
        let title = matches!(doc.blocks.first(), Some(Block::Para(p)) if p.style == crate::doc::ParaStyle::Title);
        title == (self.lead == 1)
    }

    /// Splits the current blocks into kept segments and generated runs
    pub fn plan(&self, blocks: &[Block]) -> Vec<Part> {
        self.plan_with(blocks, &|_| false)
    }

    /// [`Self::plan`], where `other` tells of a block that something outside it was changed: the
    /// text of a footnote, which AsciiDoc writes at its mark. Such a block is written anew
    pub fn plan_with(&self, blocks: &[Block], other: &dyn Fn(&Block) -> bool) -> Vec<Part> {
        let other: Vec<bool> = blocks.iter().map(other).collect();
        let parts = self.plan_of(blocks, &hashes(blocks).into_iter().zip(&other).map(|(h, o)| if *o { !h } else { h }).collect::<Vec<_>>());
        parts
            .into_iter()
            .map(|p| match p {
                Part::Fine(_, f, t) | Part::Lines(_, f, t) if other[f..t].contains(&true) => Part::Gen(f, t),
                Part::Reflow(_, j) if other[j] => Part::Gen(j, j + 1),
                p => p,
            })
            .collect()
    }

    fn plan_of(&self, blocks: &[Block], cur: &[u64]) -> Vec<Part> {
        let old = &self.hashes;
        let (n, m) = (old.len(), cur.len());
        // matched[j] = the old index that current block j equals
        let mut matched: Vec<Option<usize>> = vec![None; m];
        let mut pre = 0;
        while pre < n.min(m) && old[pre] == cur[pre] {
            matched[pre] = Some(pre);
            pre += 1;
        }
        let mut suf = 0;
        while suf < n.min(m) - pre && old[n - 1 - suf] == cur[m - 1 - suf] {
            matched[m - 1 - suf] = Some(n - 1 - suf);
            suf += 1;
        }
        let (a, b) = (&old[pre..n - suf], &cur[pre..m - suf]);
        if !a.is_empty() && !b.is_empty() && a.len().saturating_mul(b.len()) <= 16_000_000 {
            // Longest common subsequence of what is left in the middle
            let (la, lb) = (a.len(), b.len());
            let mut t = vec![0u32; (la + 1) * (lb + 1)];
            let w = lb + 1;
            for i in (0..la).rev() {
                for j in (0..lb).rev() {
                    t[i * w + j] = if a[i] == b[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
                }
            }
            let (mut i, mut j) = (0, 0);
            while i < la && j < lb {
                if a[i] == b[j] {
                    matched[pre + j] = Some(pre + i);
                    i += 1;
                    j += 1;
                } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
                    i += 1;
                } else {
                    j += 1;
                }
            }
        }
        // The segment starting at each old block
        let mut seg_at = vec![None; n];
        for (k, s) in self.segs.iter().enumerate() {
            seg_at[s.first] = Some(k);
        }
        let region = self.fine_regions(blocks, &matched, &seg_at);
        let pair = self.paragraph_pairs(blocks, &matched, &seg_at, &region);
        let lines = self.line_regions(blocks.len(), &matched, &region, &pair);
        let mut parts = Vec::new();
        let mut gen_from: Option<usize> = None;
        let mut j = 0;
        while j < m {
            if let Some((k, end)) = region[j] {
                if let Some(f) = gen_from.take() {
                    parts.push(Part::Gen(f, j));
                }
                parts.push(Part::Fine(k, j, end));
                j = end;
                continue;
            }
            if let Some(k) = pair[j] {
                if let Some(f) = gen_from.take() {
                    parts.push(Part::Gen(f, j));
                }
                parts.push(Part::Reflow(k, j));
                j += 1;
                continue;
            }
            let kept = matched[j].and_then(|o| seg_at.get(o).copied().flatten()).filter(|&k| {
                let s = &self.segs[k];
                let o = matched[j].unwrap();
                j + s.count <= m && (0..s.count).all(|d| matched[j + d] == Some(o + d))
            });
            match kept {
                Some(k) => {
                    if let Some(f) = gen_from.take() {
                        parts.push(Part::Gen(f, j));
                    }
                    parts.push(Part::Kept(k));
                    j += self.segs[k].count;
                }
                None => {
                    if let Some((k, end)) = lines[j] {
                        if let Some(f) = gen_from.take() {
                            parts.push(Part::Gen(f, j));
                        }
                        parts.push(Part::Lines(k, j, end));
                        j = end;
                        continue;
                    }
                    gen_from.get_or_insert(j);
                    j += 1;
                }
            }
        }
        if let Some(f) = gen_from {
            parts.push(Part::Gen(f, m));
        }
        parts
    }

    /// The new paragraphs that stand for an old paragraph: in a stretch of changed blocks, the
    /// i-th new block goes with the i-th old block when both stretches have the same length.
    /// For each new block, the segment of the old paragraph.
    fn paragraph_pairs(&self, blocks: &[Block], matched: &[Option<usize>], seg_at: &[Option<usize>], region: &[Option<(usize, usize)>]) -> Vec<Option<usize>> {
        let (m, n) = (blocks.len(), self.hashes.len());
        let mut pair = vec![None; m];
        let mut j = 0;
        let mut prev_old: Option<usize> = None;
        while j < m {
            if let Some(o) = matched[j] {
                prev_old = Some(o);
                j += 1;
                continue;
            }
            let a = j;
            while j < m && matched[j].is_none() {
                j += 1;
            }
            let lo = prev_old.map_or(0, |o| o + 1);
            let hi = matched.get(j).copied().flatten().unwrap_or(n);
            if hi < lo || hi - lo != j - a {
                continue;
            }
            for t in 0..j - a {
                let Some(k) = seg_at.get(lo + t).copied().flatten() else { continue };
                let s = &self.segs[k];
                if s.count == 1 && s.defs.is_empty() && region[a + t].is_none() && plain_paragraph(&blocks[a + t]) {
                    pair[a + t] = Some(k);
                }
            }
        }
        pair
    }

    /// The runs of new blocks that go with a segment of the source that was changed in some of
    /// its blocks: a block goes with the segment of the old block it equals, or of the old block
    /// it stands in for (when a stretch of changed blocks is as long as the stretch of old
    /// blocks it replaces), or it lies between two blocks of the same segment. For each start,
    /// (segment, end).
    fn line_regions(&self, m: usize, matched: &[Option<usize>], region: &[Option<(usize, usize)>], pair: &[Option<usize>]) -> Vec<Option<(usize, usize)>> {
        let n = self.hashes.len();
        let mut out: Vec<Option<(usize, usize)>> = vec![None; m];
        let mut seg_of = vec![usize::MAX; n];
        for (k, s) in self.segs.iter().enumerate() {
            for o in s.first..(s.first + s.count).min(n) {
                seg_of[o] = k;
            }
        }
        // The blocks that the finer ways take
        let mut taken = vec![false; m];
        for (j, r) in region.iter().enumerate() {
            if let Some((_, end)) = r {
                (j..*end).for_each(|x| taken[x] = true);
            }
        }
        for (j, p) in pair.iter().enumerate() {
            taken[j] |= p.is_some();
        }
        let mut assoc: Vec<Option<usize>> = vec![None; m];
        let mut j = 0;
        let mut prev_old: Option<usize> = None;
        while j < m {
            if let Some(o) = matched[j] {
                prev_old = Some(o);
                if !taken[j] && seg_of[o] != usize::MAX {
                    assoc[j] = Some(seg_of[o]);
                }
                j += 1;
                continue;
            }
            let a = j;
            while j < m && matched[j].is_none() {
                j += 1;
            }
            let lo = prev_old.map_or(0, |o| o + 1);
            let hi = matched.get(j).copied().flatten().unwrap_or(n);
            if hi >= lo && hi - lo == j - a {
                for t in 0..j - a {
                    if !taken[a + t] && seg_of[lo + t] != usize::MAX {
                        assoc[a + t] = Some(seg_of[lo + t]);
                    }
                }
            }
        }
        // A block between two blocks of the same segment goes with it
        let mut j = 0;
        while j < m {
            if assoc[j].is_some() || taken[j] {
                j += 1;
                continue;
            }
            let a = j;
            while j < m && assoc[j].is_none() && !taken[j] {
                j += 1;
            }
            if a > 0 && j < m && assoc[a - 1].is_some() && assoc[a - 1] == assoc[j] {
                let k = assoc[j];
                (a..j).for_each(|x| assoc[x] = k);
            }
        }
        // One run of blocks for each segment
        let mut runs: std::collections::BTreeMap<usize, Vec<(usize, usize)>> = Default::default();
        let mut j = 0;
        while j < m {
            if let Some(k) = assoc[j] {
                let a = j;
                while j < m && assoc[j] == Some(k) {
                    j += 1;
                }
                runs.entry(k).or_default().push((a, j));
            } else {
                j += 1;
            }
        }
        for (k, v) in runs {
            if let [(a, b)] = v[..] {
                out[a] = Some((k, b));
            }
        }
        out
    }

    /// The runs of new blocks that go with a table or a list of the source that was changed:
    /// for each start, (segment, end)
    fn fine_regions(&self, blocks: &[Block], matched: &[Option<usize>], seg_at: &[Option<usize>]) -> Vec<Option<(usize, usize)>> {
        use crate::keep_fine::{is_item_block, Kind};
        let m = blocks.len();
        let mut region: Vec<Option<(usize, usize)>> = vec![None; m];
        if self.segs.iter().all(|s| s.fine.is_none()) {
            return region;
        }
        let n = self.hashes.len();
        let mut seg_of = vec![usize::MAX; n];
        for (k, s) in self.segs.iter().enumerate() {
            for o in s.first..(s.first + s.count).min(n) {
                seg_of[o] = k;
            }
        }
        let _ = seg_at;
        // Lists: the new blocks that are matched into the segment, and the items around them
        let mut span: std::collections::BTreeMap<usize, (usize, usize, usize)> = Default::default();
        for (j, o) in matched.iter().enumerate() {
            if let Some(o) = o {
                let k = seg_of[*o];
                if k != usize::MAX && self.segs[k].fine.as_ref().is_some_and(|f| f.kind == Kind::List) {
                    let e = span.entry(k).or_insert((j, j, 0));
                    e.1 = j;
                    e.2 += 1;
                }
            }
        }
        let mut claimed = vec![false; m];
        for (k, (first, last, count)) in span {
            let s = &self.segs[k];
            let whole = count == s.count && last - first + 1 == count;
            let item = |j: Option<usize>| j.is_some_and(|j| j < m && matched[j].is_none() && is_item_block(&blocks[j]));
            if whole && !item(first.checked_sub(1)) && !item(Some(last + 1)) {
                continue;
            }
            let (mut a, mut b) = (first, last + 1);
            // A stretch of changed blocks as long as the stretch it replaces: only the blocks that
            // stand for blocks of the segment are its own (the paragraph next to it is another's)
            let run = |from: usize, step: isize| (0..).map_while(|d: isize| usize::try_from(from as isize + d * step).ok().filter(|&j| j < m && matched[j].is_none())).count();
            let (oa, ob) = (matched[first].unwrap_or(s.first), matched[last].unwrap_or(s.first));
            let gone = |from: isize, step: isize| (0..).map(|d: isize| from + d * step).take_while(|&o| o >= 0 && (o as usize) < n && !matched.contains(&Some(o as usize))).count();
            let (rb, ra) = (if first > 0 { run(first - 1, -1) } else { 0 }, run(last + 1, 1));
            let (gb, ga) = (gone(oa as isize - 1, -1), gone(ob as isize + 1, 1));
            // Otherwise the paragraphs that stand for the changed blocks outside the segment
            let own = |blocks: &mut dyn Iterator<Item = &Block>, len: usize, out: usize| len - blocks.take(out).take_while(|b| !is_item_block(b)).count();
            let before = if rb == gb { oa - s.first } else { own(&mut blocks[first - rb..first].iter(), rb, gb.saturating_sub(oa - s.first)) };
            let end = s.first + s.count - 1;
            let after = if ra == ga { end - ob } else { own(&mut blocks[last + 1..last + 1 + ra].iter().rev(), ra, ga.saturating_sub(end - ob)) };
            while a > 0 && first - a < before && matched[a - 1].is_none() && !claimed[a - 1] && (is_item_block(&blocks[a - 1]) || !whole && plain_paragraph(&blocks[a - 1])) {
                a -= 1;
            }
            while b < m && b - last - 1 < after && matched[b].is_none() && (is_item_block(&blocks[b]) || !whole && plain_paragraph(&blocks[b])) {
                b += 1;
            }
            let ok = (a..b).all(|j| !claimed[j] && matched[j].is_none_or(|o| seg_of[o] == k));
            if ok {
                (a..b).for_each(|j| claimed[j] = true);
                region[a] = Some((k, b));
            }
        }
        // Tables: the tables of a stretch of changed blocks go with the tables of the stretch
        // they replace, in order
        let mut j = 0;
        let mut prev_old: Option<usize> = None;
        while j < m {
            if let Some(o) = matched[j] {
                prev_old = Some(o);
                j += 1;
                continue;
            }
            let a = j;
            while j < m && matched[j].is_none() {
                j += 1;
            }
            let lo = prev_old.map_or(0, |o| o + 1);
            let hi = matched.get(j).copied().flatten().unwrap_or(n);
            let olds: Vec<usize> = (0..self.segs.len())
                .filter(|&k| {
                    let s = &self.segs[k];
                    s.count == 1 && s.first >= lo && s.first < hi && s.fine.as_ref().is_some_and(|f| f.kind == Kind::Table)
                })
                .collect();
            let news: Vec<usize> = (a..j).filter(|&x| !claimed[x] && matches!(blocks[x], Block::Table(_))).collect();
            if !olds.is_empty() && olds.len() == news.len() {
                for (k, x) in olds.into_iter().zip(news) {
                    region[x] = Some((k, x + 1));
                }
            }
        }
        region
    }

    /// The generator's text for the segment `k`, with as many blank lines after it as there were
    fn as_written(&self, k: usize, g: String) -> String {
        let blanks = |t: &str| t.lines().rev().take_while(|l| l.trim_matches([' ', '\t', '\r']).is_empty()).count();
        let more = blanks(&self.segs[k].text).saturating_sub(blanks(&g));
        let g = g + &"\n".repeat(more);
        if self.crlf { g.replace("\r\n", "\n").replace('\n', "\r\n") } else { g }
    }

    /// The text of changed blocks with the lines in front of them (anchors, a style name, a page
    /// break and the blank lines between them) as they were read, when that says the same
    fn with_old_lead(&self, k: usize, text: String, new: &[Block], verify: &mut dyn FnMut(&str, &str, &[Block]) -> bool) -> String {
        if self.dialect != Some(crate::keep_fine::Dialect::Adoc) {
            return text;
        }
        let lead = |t: &str| -> usize {
            t.split_inclusive('\n')
                .take_while(|l| {
                    let l = l.trim_end();
                    l.is_empty() || l == "<<<" || (l.starts_with("[[") && l.ends_with("]]")) || (l.starts_with("[.") && l.ends_with(']'))
                })
                .map(str::len)
                .sum()
        };
        let old = &self.segs[k].text;
        let (a, b) = (lead(old), lead(&text));
        if old[..a] == text[..b] || b == text.len() || a == old.len() {
            return text;
        }
        let mixed = format!("{}{}", &old[..a], &text[b..]);
        let flat = |t: &str| format!("{}\n", t.replace("\r\n", "\n").trim_end_matches('\n'));
        if verify(&flat(&mixed), &flat(&text), new) {
            mixed
        } else {
            text
        }
    }

    /// Puts the pieces together. `gen` writes the blocks `from..to` and returns their text
    /// (ending in a line end). `blank` is the blank line that separates two blocks.
    pub fn compose(
        &self,
        head: &str,
        parts: &[Part],
        blocks: &[Block],
        verify: &mut dyn FnMut(&str, &str, &[Block]) -> bool,
        mut gen: impl FnMut(usize, usize) -> String,
    ) -> String {
        let eol = if self.crlf { "\r\n" } else { "\n" };
        let mut out = String::from(head);
        let mut prev_kept: Option<usize> = None;
        let mut used = vec![false; self.segs.len()];
        let mut followed = vec![false; self.segs.len()];
        // The definitions after the blocks that were replaced or taken out stay where they were
        let place = |out: &mut String, from: usize, to: usize, followed: &mut Vec<bool>| {
            for k in from..to {
                let s = &self.segs[k];
                if followed[k] || s.after_defs.is_empty() {
                    continue;
                }
                followed[k] = true;
                let only = s.after.lines().filter(|l| !l.trim().is_empty()).eq(s.after_defs.lines().filter(|l| !l.trim().is_empty()));
                if !out.is_empty() {
                    if !out.ends_with('\n') && !out.ends_with('\r') {
                        out.push_str(eol);
                    }
                    if !out.ends_with("\n\n") && !out.ends_with("\r\n\r\n") {
                        out.push_str(eol);
                    }
                }
                out.push_str(if only { &s.after } else { &s.after_defs });
            }
        };
        let mut seen = 0;
        for (pi, part) in parts.iter().enumerate() {
            if let Part::Kept(k) | Part::Fine(k, ..) | Part::Reflow(k, _) | Part::Lines(k, ..) = part {
                place(&mut out, seen, *k, &mut followed);
                seen = seen.max(*k + 1);
            }
            let (text, kept) = match part {
                Part::Kept(k) => {
                    used[*k] = true;
                    (self.segs[*k].text.clone(), Some(*k))
                }
                Part::Gen(f, t) => {
                    let g = gen(*f, *t);
                    // A new paragraph breaks its lines like the paragraphs around it
                    let g = if *t == *f + 1 && plain_paragraph(&blocks[*f]) && !g.trim_end().contains("\n\n") {
                        match self.sample_near(parts, pi) {
                            Some(sample) => {
                                let mut check = |body: &str| verify(&format!("{body}\n"), &g, &blocks[*f..*t]);
                                crate::keep_reflow::like_paragraph(sample, &g, &mut check).unwrap_or(g)
                            }
                            None => g,
                        }
                    } else {
                        g
                    };
                    (if self.crlf { g.replace("\r\n", "\n").replace('\n', "\r\n") } else { g }, None)
                }
                Part::Reflow(k, j) => {
                    let g = self.with_references(&self.segs[*k].text, &gen(*j, *j + 1));
                    match self.reflow_paragraph(*k, &g, &blocks[*j..*j + 1], verify) {
                        Some(t) => (t, None),
                        None => match self.merge_lines(*k, &blocks[*j..*j + 1], &g, verify) {
                            Some(mixed) => (mixed, Some(*k)),
                            None => (self.as_written(*k, g), None),
                        },
                    }
                }
                Part::Fine(k, f, t) => {
                    let g = gen(*f, *t);
                    match self.merge_fine(*k, &blocks[*f..*t], &g, verify).or_else(|| self.merge_lines(*k, &blocks[*f..*t], &self.with_references(&self.segs[*k].text, &g), verify)) {
                        Some(mixed) => {
                            // (the definitions between its items stand in the text)
                            used[*k] = true;
                            (mixed, Some(*k))
                        }
                        None => (self.as_written(*k, self.with_references(&self.segs[*k].text, &g)), None),
                    }
                }
                Part::Lines(k, f, t) => {
                    let g = self.with_references(&self.segs[*k].text, &gen(*f, *t));
                    match self.merge_lines(*k, &blocks[*f..*t], &g, verify) {
                        Some(mixed) => (mixed, Some(*k)),
                        None => (self.as_written(*k, g), None),
                    }
                }
            };
            // The segment that this text stands for
            let seg = match part {
                Part::Kept(k) | Part::Fine(k, ..) | Part::Reflow(k, _) | Part::Lines(k, ..) => Some(*k),
                Part::Gen(..) => None,
            };
            let text = match (part, seg) {
                (Part::Reflow(_, f), Some(k)) => self.with_old_lead(k, text, &blocks[*f..*f + 1], verify),
                (Part::Fine(_, f, t) | Part::Lines(_, f, t), Some(k)) => self.with_old_lead(k, text, &blocks[*f..*t], verify),
                _ => text,
            };
            if text.is_empty() {
                continue;
            }
            let adjacent = matches!((prev_kept, kept), (Some(a), Some(b)) if b == a + 1);
            if pi > 0 && !out.is_empty() && !adjacent {
                // A blank line between blocks
                let ends = |s: &str| s.ends_with("\n\n") || s.ends_with("\r\n\r\n") || s.ends_with("\n\r\n");
                if !ends(&out) {
                    if !out.ends_with('\n') && !out.ends_with('\r') {
                        out.push_str(eol);
                    }
                    out.push_str(eol);
                }
            }
            out.push_str(&text);
            if let Some(k) = seg.filter(|&k| !self.segs[k].after.is_empty()) {
                if kept.is_none() && !out.ends_with("\n\n") && !out.ends_with("\r\n\r\n") {
                    out.push_str(eol);
                }
                out.push_str(&self.segs[k].after);
                followed[k] = true;
            }
            prev_kept = kept;
        }
        place(&mut out, seen, self.segs.len(), &mut followed);
        // Reference definitions of segments that were not used
        let defs: String = self.segs.iter().enumerate().flat_map(|(k, s)| [if used[k] { "" } else { s.defs.as_str() }, if followed[k] { "" } else { s.after_defs.as_str() }]).collect();
        if !defs.is_empty() {
            if !out.ends_with('\n') && !out.is_empty() {
                out.push_str(eol);
            }
            if !out.is_empty() {
                out.push_str(eol);
            }
            out.push_str(&defs);
        }
        out
    }
}

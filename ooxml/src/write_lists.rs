//! Which `w:num` each list item of a saved docx names.
//!
//! The numbers of the items that name one `w:num` run on through the whole document (ECMA-376
//! 17.9.15). An item of AsciiDoc or Markdown, or one made with the button, names no list: the page
//! starts at 1 again after an ordinary paragraph. Such items were all written with one `w:num`, so
//! the second list of a document went on from the first one in Word. Here the numbers of the page
//! and those Word would count are both counted, and a list gets a `w:num` of its own where they
//! would differ. The first list keeps the common definition.

use super::write::ListSpec;
use typeset::{Block, Document, ListKind, Paragraph, ParaStyle, Table};

/// Whose numbers Word counts together
#[derive(PartialEq, Clone)]
enum Key {
    Own(u32),
    Look(Option<ListSpec>),
}

/// The counters of a list as the page counts them, with the list of its own each level was given
#[derive(Default, Clone)]
struct Run {
    counters: Vec<usize>,
    kinds: Vec<ListKind>,
    own: Vec<Option<u32>>,
}

#[derive(Default)]
struct Page {
    run: Run,
    last: Option<u32>,
    interrupted: bool,
    parked: std::collections::BTreeMap<u32, Run>,
}

struct Lists {
    /// The package has definitions, which the items that were read name
    orig: bool,
    /// What Word has counted so far, by list and level
    word: Vec<(Key, [usize; 9])>,
    /// The new list of each changed item, by its place among the paragraphs visited
    changes: Vec<(usize, u32)>,
    at: usize,
}

impl Lists {
    fn para(&mut self, p: &Paragraph, st: &mut Page) {
        self.at += 1;
        if p.list == ListKind::None {
            if matches!(p.style, ParaStyle::Heading(_)) && st.last.is_none() {
                st.run = Run::default();
            } else {
                st.interrupted = true;
            }
            return;
        }
        // The number the page shows (`layout`)
        let goes_on = p.list_id.is_some() && p.list_id == st.last;
        if p.list_id.is_some() && !goes_on || (st.interrupted || st.last.is_some()) && !goes_on {
            let old = std::mem::take(&mut st.run);
            if let Some(id) = st.last {
                st.parked.insert(id, old);
            }
            if let Some(id) = p.list_id {
                st.run = st.parked.remove(&id).unwrap_or_default();
            }
        }
        st.interrupted = false;
        st.last = p.list_id;
        let l = (p.indent as usize).min(8);
        let r = &mut st.run;
        r.counters.resize(l + 1, 0);
        r.kinds.resize(l + 1, ListKind::None);
        r.own.resize(l + 1, None);
        if r.kinds[l] != p.list {
            (r.counters[l], r.kinds[l], r.own[l]) = (0, p.list, None);
        }
        r.counters[l] += 1;
        // The items whose list is already one of its own: a bullet (it has no number), a preset, a
        // list made here, and a list of the package
        let fixed = p.list != ListKind::Number
            || p.list_id.is_some_and(|n| self.orig || typeset::preset_of_list_id(n).is_some() || typeset::is_own_list_id(n));
        if fixed {
            return;
        }
        // A level goes with the numbered level above it
        let up = (l > 0 && r.kinds[l - 1] == ListKind::Number).then(|| r.own[l - 1]).flatten();
        let own = r.own[l].or(up);
        let mut key = own.map_or_else(|| Key::Look(ListSpec::of(p, self.orig)), Key::Own);
        if r.counters[l] == 1 && self.count(&key, l) != 0 {
            key = Key::Own(typeset::new_list_id());
        }
        if let Key::Own(id) = key {
            r.own[l] = Some(id);
            self.changes.push((self.at - 1, id));
        }
        let c = self.slot(key);
        c[l] += 1;
        c[l + 1..].fill(0);
    }

    fn count(&self, key: &Key, l: usize) -> usize {
        self.word.iter().find(|(k, _)| k == key).map_or(0, |(_, c)| c[l])
    }

    fn slot(&mut self, key: Key) -> &mut [usize; 9] {
        let i = self.word.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
            self.word.push((key, [0; 9]));
            self.word.len() - 1
        });
        &mut self.word[i].1
    }

    /// The cells of a table: each one counts by itself, except the lists with a number of their own
    fn table(&mut self, t: &Table, ids: &mut std::collections::BTreeMap<u32, Run>) {
        for c in t.rows.iter().flatten() {
            let mut st = Page { parked: std::mem::take(ids), ..Default::default() };
            for p in &c.paragraphs {
                self.para(p, &mut st);
                if let Some(n) = p.nested.as_deref() {
                    let mut inner = Default::default();
                    self.table(n, &mut inner);
                }
            }
            if let Some(id) = st.last {
                st.parked.insert(id, st.run);
            }
            *ids = st.parked;
        }
    }
}

/// The document with a list of its own for each list that would go on from another one in Word.
/// `None` when there is nothing to change
pub(crate) fn with_own_lists(doc: &Document, orig: bool) -> Option<Document> {
    let mut ls = Lists { orig, word: Vec::new(), changes: Vec::new(), at: 0 };
    let mut st = Page::default();
    let mut in_cells = std::collections::BTreeMap::new();
    for b in &doc.blocks {
        match b {
            Block::Para(p) => ls.para(p, &mut st),
            Block::Table(t) => ls.table(t, &mut in_cells),
        }
    }
    if ls.changes.is_empty() {
        return None;
    }
    let mut out = doc.clone();
    let (mut at, mut left) = (0, ls.changes.into_iter().peekable());
    let mut set = |p: &mut Paragraph| {
        if let Some((_, id)) = left.next_if(|c| c.0 == at) {
            p.list_id = Some(id);
        }
        at += 1;
    };
    typeset::each_paragraph_mut(&mut out.blocks, &mut set);
    Some(out)
}

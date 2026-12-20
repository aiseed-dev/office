//! Reverse conversion: from a text with kanji to its reading.
//!
//! The dictionary is the Mozc open source dictionary (`dictionary_oss`), turned
//! into one file by `office-yomi-gen` (see [`build`]). A Viterbi search over the
//! words found at each position of the text picks the cheapest path, with the
//! word costs and the connection costs of Mozc. This is the reverse of Mozc's
//! conversion, so it gets the same words and the same readings Mozc would have
//! typed them with.
//!
//! File layout (all numbers little endian):
//!
//! ```text
//! header (64 bytes)
//!   0  magic "OWYOMI01"
//!   8  u32 n_surf      number of surfaces
//!  12  u32 n_conn      size of the connection matrix (ids 0..n_conn)
//!  16  u32 max_chars   longest surface, in characters
//!  20  u16 id_noun     id used for unknown words (general noun)
//!  22  u16 id_symbol   id used for symbols and ASCII runs
//!  24  u32 off_index   u32[n_surf]: offset of each record, in order of surface
//!  28  u32 off_records
//!  32  u32 off_pool    reading pool
//!  36  u32 off_matrix  run length coded matrix
//!  40  u32 off_meta    UTF-8 text: where the data came from
//!  44  u32 len_meta
//!  48  u32 off_defs    UTF-8 text: the part of speech of each id, one line per id
//!                      (Mozc id.def, `id part,of,speech,...`). 0 in older files
//!  52  u32 len_defs
//! record: u8 surface_len, surface (UTF-8), u8 n, n * entry
//! entry : u32 reading (offset in the pool, or 0xFFFFFFFF for "the surface in
//!         hiragana"), u16 left id, u16 right id, u16 cost
//! pool  : u8 len, bytes (hiragana in one byte, see `pack_reading`)
//! matrix: for each row, runs of (u16 value, LEB128 length) that add up to n_conn
//!
//! The magic stays `OWYOMI01`: the part of speech table sits after the old
//! sections and an older file without it is read as before (`has_pos` is false).
//! ```
//!
//! The surfaces are sorted by their UTF-8 bytes, so all words that start with
//! the text at a position form one range that gets narrower with each character.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MAGIC: &[u8; 8] = b"OWYOMI01";
pub const FILE_NAME: &str = "officework-yomi.bin";
const NO_POOL: u32 = 0xFFFF_FFFF;
const HEADER: usize = 64;
const ENTRY: usize = 10;

/// Cost of one unknown kana or symbol. Higher than the usual word, so that a
/// known word wins over a run of unknown characters.
const COST_UNKNOWN_KANA: i32 = 7000;
const COST_UNKNOWN_SYMBOL: i32 = 3000;
/// An unknown kanji. Very high: any known word with a reading wins over it.
const COST_UNKNOWN_KANJI: i32 = 30000;

/// Single kanji and the reading they take after a kanji (`者` is しゃ in 確認者, もの in 若者
/// and 働き者, which the dictionary has as words of their own)
const AFTER_KANJI: &[(&str, &str)] = &[("者", "しゃ"), ("物", "ぶつ")];

/// One piece of the answer. `reading` is in hiragana. For a kanji that no word
/// covers, `known` is false and `reading` is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub range: Range<usize>,
    pub reading: String,
    pub known: bool,
    /// The left and right ids of the chosen word (see [`Yomi::pos`])
    pub left: u16,
    pub right: u16,
}

/// One dictionary entry of a surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub reading: String,
    pub left: u16,
    pub right: u16,
    pub cost: u16,
}

pub struct Yomi {
    data: Vec<u8>,
    conn: Vec<u16>,
    n_surf: usize,
    n_conn: usize,
    max_chars: usize,
    id_noun: u16,
    id_symbol: u16,
    off_index: usize,
    off_pool: usize,
    meta: String,
    /// The part of speech of each id (empty if the file has none)
    defs: Vec<String>,
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn u16_at(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

/// Katakana to hiragana. Anything else stays.
pub fn kata_to_hira(s: &str) -> String {
    s.chars()
        .map(|c| {
            let o = c as u32;
            if (0x30A1..=0x30F6).contains(&o) {
                char::from_u32(o - 0x60).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

pub(crate) fn is_kana(c: char) -> bool {
    let o = c as u32;
    (0x3041..=0x3096).contains(&o) || (0x30A1..=0x30FA).contains(&o) || o == 0x30FC || o == 0x309D || o == 0x309E || o == 0x30FD || o == 0x30FE
}

pub(crate) fn is_kanji(c: char) -> bool {
    let o = c as u32;
    (0x4E00..=0x9FFF).contains(&o)
        || (0x3400..=0x4DBF).contains(&o)
        || (0xF900..=0xFAFF).contains(&o)
        || (0x20000..=0x2FFFF).contains(&o)
        || o == 0x3005
        || o == 0x3007
}

fn is_ascii_word(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// Reading bytes: hiragana take one byte (1..=0x56), ー one byte (0x57),
/// ASCII `0x80 | c`, anything else `0xFF` and the code point in three bytes.
pub fn pack_reading(s: &str, out: &mut Vec<u8>) {
    for c in s.chars() {
        let o = c as u32;
        if (0x3041..=0x3096).contains(&o) {
            out.push((o - 0x3041 + 1) as u8);
        } else if o == 0x30FC {
            out.push(0x57);
        } else if o < 0x80 {
            out.push(0x80 | o as u8);
        } else {
            out.push(0xFF);
            out.extend_from_slice(&[(o >> 16) as u8, (o >> 8) as u8, o as u8]);
        }
    }
}

fn unpack_reading(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 3);
    let mut i = 0;
    while i < b.len() {
        let x = b[i];
        i += 1;
        match x {
            1..=0x56 => s.push(char::from_u32(0x3041 + x as u32 - 1).unwrap_or('?')),
            0x57 => s.push('ー'),
            0xFF if i + 3 <= b.len() => {
                let o = ((b[i] as u32) << 16) | ((b[i + 1] as u32) << 8) | b[i + 2] as u32;
                s.push(char::from_u32(o).unwrap_or('?'));
                i += 3;
            }
            0x80..=0xFE => s.push((x & 0x7F) as char),
            _ => {}
        }
    }
    s
}

impl Yomi {
    /// Reads the file at `path`.
    pub fn open(path: &Path) -> Result<Yomi, String> {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Yomi::from_bytes(data)
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Yomi, String> {
        if data.len() < HEADER || &data[..8] != MAGIC {
            return Err("not a reading dictionary file".into());
        }
        let n_surf = u32_at(&data, 8) as usize;
        let n_conn = u32_at(&data, 12) as usize;
        let max_chars = u32_at(&data, 16) as usize;
        let id_noun = u16_at(&data, 20);
        let id_symbol = u16_at(&data, 22);
        let off_index = u32_at(&data, 24) as usize;
        let off_pool = u32_at(&data, 32) as usize;
        let off_matrix = u32_at(&data, 36) as usize;
        let off_meta = u32_at(&data, 40) as usize;
        let len_meta = u32_at(&data, 44) as usize;
        if n_conn == 0 || off_index + 4 * n_surf > data.len() || off_pool > data.len() || off_matrix > data.len() || off_meta + len_meta > data.len() {
            return Err("the reading dictionary file is cut short".into());
        }
        let conn = decode_matrix(&data[off_matrix..], n_conn)?;
        let meta = String::from_utf8_lossy(&data[off_meta..off_meta + len_meta]).into_owned();
        let off_defs = u32_at(&data, 48) as usize;
        let len_defs = u32_at(&data, 52) as usize;
        let mut defs: Vec<String> = Vec::new();
        if off_defs > 0 && off_defs + len_defs <= data.len() {
            for line in String::from_utf8_lossy(&data[off_defs..off_defs + len_defs]).lines() {
                if let Some((i, pos)) = line.split_once(' ') {
                    if let Ok(i) = i.parse::<usize>() {
                        if defs.len() <= i {
                            defs.resize(i + 1, String::new());
                        }
                        defs[i] = pos.to_string();
                    }
                }
            }
        }
        Ok(Yomi { data, conn, n_surf, n_conn, max_chars, id_noun, id_symbol, off_index, off_pool, meta, defs })
    }

    /// Whether the file knows the part of speech of its ids.
    pub fn has_pos(&self) -> bool {
        !self.defs.is_empty()
    }

    /// The part of speech of an id as Mozc writes it: `名詞,非自立,一般,*,*,*,こと`
    /// (part of speech, three subdivisions, conjugation type, conjugation form,
    /// base form). Empty if the file has no table or the id is unknown.
    pub fn pos(&self, id: u16) -> &str {
        self.defs.get(id as usize).map(String::as_str).unwrap_or("")
    }

    /// Where the data came from (the Mozc commit and the licences).
    pub fn meta(&self) -> &str {
        &self.meta
    }

    fn record(&self, i: usize) -> usize {
        u32_at(&self.data, self.off_index + 4 * i) as usize
    }

    fn surface_of(&self, i: usize) -> &[u8] {
        let r = self.record(i);
        let n = self.data[r] as usize;
        &self.data[r + 1..r + 1 + n]
    }

    /// The cost of a word with right id `prev_right` followed by one with left id `next_left`.
    pub fn connection_cost(&self, prev_right: u16, next_left: u16) -> i32 {
        self.cost_conn(prev_right, next_left)
    }

    fn cost_conn(&self, prev_right: u16, next_left: u16) -> i32 {
        let (r, l) = (prev_right as usize, next_left as usize);
        if r < self.n_conn && l < self.n_conn {
            self.conn[r * self.n_conn + l] as i32
        } else {
            0
        }
    }

    /// The range of surfaces (indexes) between `lo` and `hi` that start with `p`.
    fn narrow(&self, lo: usize, hi: usize, p: &[u8]) -> (usize, usize) {
        let starts = |s: &[u8]| -> std::cmp::Ordering {
            // Compare the surface cut to the length of `p` with `p`
            let k = s.len().min(p.len());
            s[..k].cmp(&p[..k]).then(if s.len() < p.len() { std::cmp::Ordering::Less } else { std::cmp::Ordering::Equal })
        };
        let (mut a, mut b) = (lo, hi);
        while a < b {
            let m = (a + b) / 2;
            if starts(self.surface_of(m)) == std::cmp::Ordering::Less {
                a = m + 1;
            } else {
                b = m;
            }
        }
        let start = a;
        let (mut a, mut b) = (start, hi);
        while a < b {
            let m = (a + b) / 2;
            if starts(self.surface_of(m)) == std::cmp::Ordering::Greater {
                b = m;
            } else {
                a = m + 1;
            }
        }
        (start, a)
    }

    fn entries_of(&self, i: usize) -> Vec<(u32, u16, u16, u16)> {
        let r = self.record(i);
        let n = self.data[r] as usize;
        let at = r + 1 + n;
        let cnt = self.data[at] as usize;
        (0..cnt)
            .map(|k| {
                let e = at + 1 + k * ENTRY;
                (u32_at(&self.data, e), u16_at(&self.data, e + 4), u16_at(&self.data, e + 6), u16_at(&self.data, e + 8))
            })
            .collect()
    }

    fn reading_of(&self, surface: &str, pool: u32) -> String {
        if pool == NO_POOL {
            return kata_to_hira(surface);
        }
        let at = self.off_pool + pool as usize;
        let n = self.data[at] as usize;
        unpack_reading(&self.data[at + 1..at + 1 + n])
    }

    /// All entries of one surface, cheapest first.
    pub fn lookup(&self, surface: &str) -> Vec<Entry> {
        let (a, b) = self.narrow(0, self.n_surf, surface.as_bytes());
        for i in a..b {
            if self.surface_of(i) == surface.as_bytes() {
                let mut v: Vec<Entry> = self
                    .entries_of(i)
                    .into_iter()
                    .map(|(p, l, r, c)| Entry { reading: self.reading_of(surface, p), left: l, right: r, cost: c })
                    .collect();
                v.sort_by_key(|e| e.cost);
                return v;
            }
        }
        Vec::new()
    }

    /// The words that are read as one of `readings` (hiragana), with their kanji
    /// spelled out: reading -> (surface, entry). Words written in kana only are
    /// left out. It walks the whole file once (tens of milliseconds), so ask for
    /// all the readings of a text at once.
    pub fn homophones(&self, readings: &std::collections::HashSet<String>) -> std::collections::HashMap<String, Vec<(String, Entry)>> {
        use std::collections::HashMap;
        let mut out: HashMap<String, Vec<(String, Entry)>> = HashMap::new();
        // The offsets of the pool that hold a wanted reading
        let mut wanted: HashMap<u32, &String> = HashMap::new();
        let packed: HashMap<Vec<u8>, &String> = readings
            .iter()
            .map(|r| {
                let mut b = Vec::new();
                pack_reading(r, &mut b);
                (b, r)
            })
            .collect();
        let end = self.off_matrix_start();
        let mut at = self.off_pool + 1;
        while at < end {
            let n = self.data[at] as usize;
            if at + 1 + n > end {
                break;
            }
            let bytes = &self.data[at + 1..at + 1 + n];
            if let Some(r) = packed.get(bytes) {
                wanted.insert((at - self.off_pool) as u32, *r);
            }
            at += 1 + n;
        }
        for i in 0..self.n_surf {
            let r = self.record(i);
            let n = self.data[r] as usize;
            let cnt_at = r + 1 + n;
            let cnt = self.data[cnt_at] as usize;
            let mut surface: Option<String> = None;
            for k in 0..cnt {
                let e = cnt_at + 1 + k * ENTRY;
                let pool = u32_at(&self.data, e);
                if let Some(reading) = wanted.get(&pool) {
                    let s = surface.get_or_insert_with(|| String::from_utf8_lossy(&self.data[r + 1..r + 1 + n]).into_owned());
                    out.entry((*reading).clone()).or_default().push((
                        s.clone(),
                        Entry { reading: (*reading).clone(), left: u16_at(&self.data, e + 4), right: u16_at(&self.data, e + 6), cost: u16_at(&self.data, e + 8) },
                    ));
                }
            }
        }
        out
    }

    /// Where the pool ends (the matrix starts).
    fn off_matrix_start(&self) -> usize {
        u32_at(&self.data, 36) as usize
    }

    /// Every word that starts at `text[at..]` as (end, surface index).
    fn words_at(&self, text: &str, at: usize, out: &mut Vec<(usize, usize)>) {
        out.clear();
        let (mut lo, mut hi) = (0, self.n_surf);
        let mut end = at;
        for (k, c) in text[at..].chars().enumerate() {
            if k >= self.max_chars {
                break;
            }
            end += c.len_utf8();
            let (a, b) = self.narrow(lo, hi, &text.as_bytes()[at..end]);
            if a >= b {
                break;
            }
            if self.surface_of(a) == &text.as_bytes()[at..end] {
                out.push((end, a));
            }
            lo = a;
            hi = b;
        }
    }

    /// The reading of each piece of `text`, in order. The pieces cover the whole text.
    pub fn parts(&self, text: &str) -> Vec<Part> {
        struct Node {
            from: usize,
            to: usize,
            left: u16,
            right: u16,
            reading: Option<String>,
            best: i64,
            back: usize,
        }
        const NONE: usize = usize::MAX;
        let mut nodes: Vec<Node> = Vec::new();
        // nodes that end at a byte position
        let mut ending: Vec<Vec<usize>> = vec![Vec::new(); text.len() + 1];
        // the begin of the text: node 0 is BOS
        nodes.push(Node { from: 0, to: 0, left: 0, right: 0, reading: Some(String::new()), best: 0, back: NONE });
        ending[0].push(0);
        let mut words = Vec::new();
        let boundaries: Vec<usize> = text.char_indices().map(|(i, _)| i).chain(std::iter::once(text.len())).collect();
        for &at in &boundaries {
            if at == text.len() {
                break;
            }
            if ending[at].is_empty() {
                continue;
            }
            let mut cand: Vec<Node> = Vec::new();
            self.words_at(text, at, &mut words);
            for &(end, si) in &words {
                let surf = &text[at..end];
                let first = cand.len();
                for (p, l, r, c) in self.entries_of(si) {
                    cand.push(Node { from: at, to: end, left: l, right: r, reading: Some(self.reading_of(surf, p)), best: c as i64, back: NONE });
                }
                // A single kanji that follows a kanji reads as a Sino-Japanese word
                // (確認者 かくにんしゃ), though the dictionary also has the native reading (もの)
                // at nearly the same cost for it as a suffix
                if let Some((_, on)) = AFTER_KANJI.iter().find(|(k, _)| *k == surf) {
                    if text[..at].chars().next_back().is_some_and(is_kanji)
                        && cand[first..].iter().any(|n| n.reading.as_deref() == Some(*on))
                    {
                        let mut i = first;
                        cand.retain(|n| {
                            let keep = i < first || n.reading.as_deref() == Some(*on);
                            i += 1;
                            keep
                        });
                    }
                }
            }
            // unknown words: one kana, one ASCII run, one symbol, one kanji
            let c = text[at..].chars().next().unwrap_or(' ');
            let clen = c.len_utf8();
            if is_kana(c) {
                let s = &text[at..at + clen];
                cand.push(Node { from: at, to: at + clen, left: self.id_noun, right: self.id_noun, reading: Some(kata_to_hira(s)), best: COST_UNKNOWN_KANA as i64, back: NONE });
            } else if is_ascii_word(c) {
                let mut end = at;
                for d in text[at..].chars() {
                    if !is_ascii_word(d) {
                        break;
                    }
                    end += d.len_utf8();
                }
                cand.push(Node { from: at, to: end, left: self.id_symbol, right: self.id_symbol, reading: Some(text[at..end].to_string()), best: COST_UNKNOWN_SYMBOL as i64, back: NONE });
            } else if is_kanji(c) {
                cand.push(Node { from: at, to: at + clen, left: self.id_noun, right: self.id_noun, reading: None, best: COST_UNKNOWN_KANJI as i64, back: NONE });
            } else {
                let s = &text[at..at + clen];
                cand.push(Node { from: at, to: at + clen, left: self.id_symbol, right: self.id_symbol, reading: Some(s.to_string()), best: COST_UNKNOWN_SYMBOL as i64, back: NONE });
            }
            for mut n in cand {
                let mut best = i64::MAX;
                let mut back = NONE;
                for &p in &ending[at] {
                    let v = nodes[p].best + self.cost_conn(nodes[p].right, n.left) as i64;
                    if v < best {
                        best = v;
                        back = p;
                    }
                }
                n.best += best;
                n.back = back;
                let id = nodes.len();
                ending[n.to].push(id);
                nodes.push(n);
            }
        }
        // the end: connection to EOS is zero for every node, so the cheapest wins
        let mut best = i64::MAX;
        let mut last = NONE;
        for &p in &ending[text.len()] {
            if nodes[p].best < best {
                best = nodes[p].best;
                last = p;
            }
        }
        let mut out = Vec::new();
        let mut cur = last;
        while cur != NONE && cur != 0 {
            let n = &nodes[cur];
            let known = n.reading.is_some();
            out.push(Part { range: n.from..n.to, reading: n.reading.clone().unwrap_or_default(), known, left: n.left, right: n.right });
            cur = n.back;
        }
        out.reverse();
        // join neighbours that are both unknown kanji into one piece
        let mut joined: Vec<Part> = Vec::new();
        for p in out {
            match joined.last_mut() {
                Some(q) if !q.known && !p.known => q.range.end = p.range.end,
                _ => joined.push(p),
            }
        }
        joined
    }

    /// The size of the file in bytes.
    pub fn size(&self) -> usize {
        self.data.len()
    }
}

fn decode_matrix(b: &[u8], n: usize) -> Result<Vec<u16>, String> {
    let mut v = Vec::with_capacity(n * n);
    let mut i = 0;
    while v.len() < n * n {
        if i + 3 > b.len() {
            return Err("the connection matrix is cut short".into());
        }
        let val = u16_at(b, i);
        i += 2;
        let mut len = 0usize;
        let mut shift = 0;
        loop {
            let x = *b.get(i).ok_or("the connection matrix is cut short")?;
            i += 1;
            len |= ((x & 0x7F) as usize) << shift;
            shift += 7;
            if x & 0x80 == 0 {
                break;
            }
        }
        if v.len() + len > n * n {
            return Err("the connection matrix is broken".into());
        }
        v.resize(v.len() + len, val);
    }
    Ok(v)
}

/// Building the file. Used by `office-yomi-gen` and by the tests.
pub mod build {
    use super::*;
    use std::collections::HashMap;

    pub struct Builder {
        /// surface -> entries (reading, left, right, cost)
        words: HashMap<String, Vec<(String, u16, u16, u16)>>,
        /// The text of the part of speech table (`id.def`)
        defs: String,
    }

    impl Default for Builder {
        fn default() -> Self {
            Builder::new()
        }
    }

    impl Builder {
        pub fn new() -> Builder {
            Builder { words: HashMap::new(), defs: String::new() }
        }

        pub fn add(&mut self, reading: &str, left: u16, right: u16, cost: u16, surface: &str) {
            // Surfaces of ASCII letters and digits only are read as themselves
            if surface.is_empty() || surface.is_ascii() {
                return;
            }
            self.words.entry(surface.to_string()).or_default().push((reading.to_string(), left, right, cost));
        }

        /// The part of speech of each id: Mozc `id.def` text, one `id part,of,speech` line each.
        pub fn set_pos_table(&mut self, defs: &str) {
            self.defs = defs.to_string();
        }

        /// `matrix` has `n * n` costs, row = right id of the word before, column =
        /// left id of the word after.
        pub fn finish(self, matrix: &[u16], n: usize, id_noun: u16, id_symbol: u16, meta: &str) -> Result<Vec<u8>, String> {
            if matrix.len() != n * n {
                return Err("the connection matrix has the wrong size".into());
            }
            let mut keys: Vec<&String> = self.words.keys().collect();
            keys.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            let mut max_chars = 1;
            let mut pool: Vec<u8> = vec![0]; // offset 0 is never used
            let mut pool_at: HashMap<Vec<u8>, u32> = HashMap::new();
            let mut records: Vec<u8> = Vec::new();
            let mut index: Vec<u32> = Vec::with_capacity(keys.len());
            for k in &keys {
                if k.len() > 255 {
                    return Err(format!("a surface is too long: {k}"));
                }
                max_chars = max_chars.max(k.chars().count());
                index.push(records.len() as u32);
                let mut es = self.words[*k].clone();
                es.sort_by_key(|e| e.3);
                es.dedup();
                es.truncate(255);
                records.push(k.len() as u8);
                records.extend_from_slice(k.as_bytes());
                records.push(es.len() as u8);
                let own = kata_to_hira(k);
                for (reading, l, r, c) in &es {
                    let off = if *reading == own {
                        NO_POOL
                    } else {
                        let mut packed = Vec::new();
                        pack_reading(reading, &mut packed);
                        if packed.len() > 255 {
                            return Err(format!("a reading is too long: {reading}"));
                        }
                        *pool_at.entry(packed.clone()).or_insert_with(|| {
                            let at = pool.len() as u32;
                            pool.push(packed.len() as u8);
                            pool.extend_from_slice(&packed);
                            at
                        })
                    };
                    records.extend_from_slice(&off.to_le_bytes());
                    records.extend_from_slice(&l.to_le_bytes());
                    records.extend_from_slice(&r.to_le_bytes());
                    records.extend_from_slice(&c.to_le_bytes());
                }
            }
            let mut mat: Vec<u8> = Vec::new();
            for row in matrix.chunks(n.max(1)) {
                let mut i = 0;
                while i < row.len() {
                    let mut j = i + 1;
                    while j < row.len() && row[j] == row[i] {
                        j += 1;
                    }
                    mat.extend_from_slice(&row[i].to_le_bytes());
                    let mut len = j - i;
                    loop {
                        let b = (len & 0x7F) as u8;
                        len >>= 7;
                        if len == 0 {
                            mat.push(b);
                            break;
                        }
                        mat.push(b | 0x80);
                    }
                    i = j;
                }
            }
            let off_index = HEADER;
            let off_records = off_index + 4 * index.len();
            let off_pool = off_records + records.len();
            let off_matrix = off_pool + pool.len();
            let off_meta = off_matrix + mat.len();
            let off_defs = off_meta + meta.len();
            let mut out = Vec::with_capacity(off_defs + self.defs.len());
            out.extend_from_slice(MAGIC);
            for v in [keys.len() as u32, n as u32, max_chars as u32] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&id_noun.to_le_bytes());
            out.extend_from_slice(&id_symbol.to_le_bytes());
            for v in [off_index as u32, off_records as u32, off_pool as u32, off_matrix as u32, off_meta as u32, meta.len() as u32] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            let (od, ld) = if self.defs.is_empty() { (0u32, 0u32) } else { (off_defs as u32, self.defs.len() as u32) };
            out.extend_from_slice(&od.to_le_bytes());
            out.extend_from_slice(&ld.to_le_bytes());
            out.resize(HEADER, 0);
            // The index holds offsets inside the records section; make them absolute
            for v in &index {
                out.extend_from_slice(&(v + off_records as u32).to_le_bytes());
            }
            out.extend_from_slice(&records);
            out.extend_from_slice(&pool);
            out.extend_from_slice(&mat);
            out.extend_from_slice(meta.as_bytes());
            out.extend_from_slice(self.defs.as_bytes());
            Ok(out)
        }
    }

    /// Reads a Mozc `dictionary_oss` folder and returns the file. `meta` goes into the file.
    pub fn from_mozc_dir(dir: &Path, meta: &str) -> Result<Vec<u8>, String> {
        let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        let mut b = Builder::new();
        for i in 0..10 {
            let p = dir.join(format!("dictionary{i:02}.txt"));
            let text = std::fs::read_to_string(&p).map_err(|e| err(&p, e))?;
            for line in text.lines() {
                let f: Vec<&str> = line.split('\t').collect();
                // A sixth field marks a spelling correction: not a reading
                if f.len() != 5 {
                    continue;
                }
                let (Ok(l), Ok(r), Ok(c)) = (f[1].parse::<u16>(), f[2].parse::<u16>(), f[3].parse::<u32>()) else { continue };
                b.add(f[0], l, r, c.min(u16::MAX as u32) as u16, f[4]);
            }
        }
        let p = dir.join("connection_single_column.txt");
        let text = std::fs::read_to_string(&p).map_err(|e| err(&p, e))?;
        let mut lines = text.lines();
        let n: usize = lines.next().and_then(|s| s.trim().parse().ok()).ok_or("the matrix size is missing")?;
        let matrix: Vec<u16> = lines.map(|s| s.trim().parse::<i32>().unwrap_or(0).clamp(0, u16::MAX as i32) as u16).collect();
        let p = dir.join("id.def");
        let defs = std::fs::read_to_string(&p).map_err(|e| err(&p, e))?;
        let find = |pos: &str| -> Result<u16, String> {
            defs.lines()
                .find_map(|l| l.split_once(' ').filter(|(_, r)| *r == pos).and_then(|(i, _)| i.parse().ok()))
                .ok_or(format!("id.def has no {pos}"))
        };
        let noun = find("名詞,一般,*,*,*,*,*")?;
        let symbol = find("記号,一般,*,*,*,*,*")?;
        b.set_pos_table(&defs);
        b.finish(&matrix, n, noun, symbol, meta)
    }
}

/// The folder of the current user where [`install_from`] puts the dictionary:
/// `$XDG_DATA_HOME/officework/yomi` or `~/.local/share/officework/yomi` on Linux,
/// `~/Library/Application Support/officework/yomi` on a Mac and
/// `%APPDATA%\officework\yomi` on Windows.
pub fn user_dir() -> Option<PathBuf> {
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    if cfg!(target_os = "windows") {
        return var("APPDATA").map(|a| PathBuf::from(a).join("officework").join("yomi"));
    }
    if cfg!(target_os = "macos") {
        return var("HOME").map(|h| PathBuf::from(h).join("Library/Application Support/officework/yomi"));
    }
    if let Some(x) = var("XDG_DATA_HOME") {
        return Some(PathBuf::from(x).join("officework/yomi"));
    }
    var("HOME").map(|h| PathBuf::from(h).join(".local/share/officework/yomi"))
}

/// Where the dictionary file is looked for, in order.
pub fn search_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("OFFICEWORK_YOMI") {
        if !p.is_empty() {
            let p = PathBuf::from(p);
            v.push(if p.is_dir() { p.join(FILE_NAME) } else { p });
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            v.push(d.join(FILE_NAME));
            v.push(d.join("yomi").join(FILE_NAME));
            // <prefix>/bin/exe and <prefix>/share/officework/yomi/
            v.push(d.join("../share/officework/yomi").join(FILE_NAME));
            // Mac app bundle: Contents/MacOS/exe and Contents/Resources/
            v.push(d.join("../Resources/yomi").join(FILE_NAME));
        }
    }
    v.push(PathBuf::from("/usr/share/officework/yomi").join(FILE_NAME));
    // The folder of the user: the same place on every OS as `user_dir`, and on
    // Linux also the two the package of a distribution may use
    if let Some(d) = user_dir() {
        v.push(d.join(FILE_NAME));
    }
    if let Ok(h) = std::env::var("HOME") {
        v.push(PathBuf::from(h).join(".local/share/officework/yomi").join(FILE_NAME));
    }
    v
}

/// The loaded dictionary. Kept for the life of the program (a replaced one is
/// leaked: it is 40 MB and replacing it happens once, when the user installs).
static GLOBAL: Mutex<Option<&'static Yomi>> = Mutex::new(None);

/// The reading the dictionary gives for `text`, in katakana (the form the reading of a phonetic
/// guide is kept in), and whether every kanji had one (a kanji without a reading stays as it is).
/// `None` when the dictionary is not installed.
pub fn katakana_reading(text: &str) -> Option<(String, bool)> {
    let y = global()?;
    let mut out = String::new();
    let mut complete = true;
    for p in y.parts(text) {
        if p.known {
            out.push_str(&p.reading);
        } else {
            complete = false;
            out.push_str(&text[p.range]);
        }
    }
    Some((super::typed::hira_to_kata(&out), complete))
}

/// The installed dictionary, loaded once. `None` if it is not installed. A missing
/// file is looked for again at the next call, so a file put in place while the
/// program runs (or `OFFICEWORK_YOMI` set later) is found.
pub fn global() -> Option<&'static Yomi> {
    let mut g = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(y) = *g {
        return Some(y);
    }
    for p in search_paths() {
        if p.is_file() {
            if let Ok(y) = Yomi::open(&p) {
                let y: &'static Yomi = Box::leak(Box::new(y));
                *g = Some(y);
                return Some(y);
            }
        }
    }
    None
}

/// Forget the loaded dictionary and load again from the first place that has
/// one. Used after the user installs a new file.
pub fn reload() -> Option<&'static Yomi> {
    *GLOBAL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    global()
}

/// The largest file taken from an archive. The real file is about 40 MB.
const MAX_FILE: u64 = 400 * 1024 * 1024;

/// Put the dictionary the user chose into `dir`. `src` is either the file
/// itself (`officework-yomi.bin`) or a zip that holds it (and the licence text,
/// which is copied next to it). The header is checked before anything is
/// written, and the file is put in place under a temporary name first, so a
/// broken download does not replace a good dictionary. Returns the new path.
pub fn install_into(src: &Path, dir: &Path) -> Result<PathBuf, String> {
    use std::io::Read;
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", src.display());
    let raw = std::fs::read(src).map_err(|e| fail(&e))?;
    let (data, licence) = if raw.starts_with(MAGIC) {
        (raw, None)
    } else if raw.starts_with(b"PK") {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(raw)).map_err(|e| fail(&e))?;
        let mut data = None;
        let mut licence = None;
        for i in 0..z.len() {
            let mut f = z.by_index(i).map_err(|e| fail(&e))?;
            let name = f.name().rsplit('/').next().unwrap_or("").to_string();
            if f.is_dir() || f.size() > MAX_FILE {
                continue;
            }
            let mut buf = Vec::with_capacity(f.size() as usize);
            if name == FILE_NAME {
                f.by_ref().take(MAX_FILE).read_to_end(&mut buf).map_err(|e| fail(&e))?;
                data = Some(buf);
            } else if name.starts_with("LICENSE") && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
                f.by_ref().take(MAX_FILE).read_to_end(&mut buf).map_err(|e| fail(&e))?;
                licence = Some((name, buf));
            }
        }
        (data.ok_or_else(|| fail(&format!("the zip has no {FILE_NAME}")))?, licence)
    } else {
        return Err(fail(&"not a reading dictionary (officework-yomi) file"));
    };
    // The same check the program makes when it loads the file
    Yomi::from_bytes(data.clone()).map_err(|e| fail(&e))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dest = dir.join(FILE_NAME);
    let tmp = dir.join(format!("{FILE_NAME}.part"));
    std::fs::write(&tmp, &data).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    if let Some((name, text)) = licence {
        // Only a plain file name, never a path out of the folder
        let _ = std::fs::write(dir.join(name), text);
    }
    Ok(dest)
}

/// [`install_into`] the folder of the user ([`user_dir`]), then load it (see
/// [`reload`]), so that it is used without a restart. Returns the new path.
pub fn install_from(src: &Path) -> Result<PathBuf, String> {
    let dir = user_dir().ok_or("the folder of the user is not known (HOME is not set)")?;
    let dest = install_into(src, &dir)?;
    reload();
    Ok(dest)
}

/// Whether a dictionary file is in one of the places (cheap: no file is read).
pub fn is_installed() -> bool {
    search_paths().iter().any(|p| p.is_file())
}

/// The readings of the pieces of `text`. `None` if the dictionary is not installed.
pub fn readings(text: &str) -> Option<Vec<Part>> {
    global().map(|y| y.parts(text))
}

/// The reading of `text` in hiragana. Kanji that no word covers stay as they are.
/// `None` if the dictionary is not installed.
pub fn reading(text: &str) -> Option<String> {
    let y = global()?;
    let mut s = String::new();
    for p in y.parts(text) {
        if p.known {
            s.push_str(&p.reading);
        } else {
            s.push_str(&text[p.range]);
        }
    }
    Some(s)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small dictionary built in the test. Ids: 0 BOS/EOS, 1 noun, 2 particle, 3 symbol.
    pub(crate) fn tiny() -> Yomi {
        Yomi::from_bytes(tiny_bytes()).unwrap()
    }

    pub(crate) fn tiny_bytes() -> Vec<u8> {
        let mut b = build::Builder::new();
        // 人気: two readings, にんき is cheaper alone, ひとけ after の-less context
        b.add("にんき", 1, 1, 3000, "人気");
        b.add("ひとけ", 1, 1, 4000, "人気");
        b.add("ひと", 1, 1, 3500, "人");
        b.add("き", 1, 1, 6000, "気");
        b.add("ろじ", 1, 1, 3000, "路地");
        b.add("あるく", 1, 1, 2000, "歩く");
        b.add("の", 2, 2, 100, "の");
        b.add("を", 2, 2, 100, "を");
        b.add("ない", 2, 2, 1500, "ない");
        b.add("ほうこく", 1, 1, 2500, "報告");
        b.add("しょ", 1, 1, 4000, "書");
        b.add("ほうこくしょ", 1, 1, 2800, "報告書");
        b.add("こーひー", 1, 1, 2000, "コーヒー");
        b.add("かくにん", 1, 1, 2500, "確認");
        b.add("もの", 1, 1, 340, "者");
        b.add("しゃ", 1, 1, 350, "者");
        b.add("わかもの", 1, 1, 3000, "若者");
        b.add("わか", 1, 1, 3000, "若");
        b.add("もの", 1, 1, 340, "物");
        b.add("ぶつ", 1, 1, 400, "物");
        let n = 4;
        let mut m = vec![1000u16; n * n];
        // Nothing costs to end; a particle cannot start a text
        for r in 0..n {
            m[r * n] = 0;
        }
        m[2] = 8000;
        b.finish(&m, n, 1, 3, "test").unwrap()
    }

    fn read(y: &Yomi, t: &str) -> String {
        y.parts(t).iter().map(|p| if p.known { p.reading.clone() } else { t[p.range.clone()].to_string() }).collect()
    }

    #[test]
    fn picks_the_cheapest_path() {
        let y = tiny();
        assert_eq!(read(&y, "報告書"), "ほうこくしょ");
        assert_eq!(read(&y, "人気のない路地を歩く"), "にんきのないろじをあるく");
    }

    #[test]
    fn kana_ascii_and_symbols_read_as_themselves() {
        let y = tiny();
        assert_eq!(read(&y, "ABC123です、"), "ABC123です、");
        // Katakana is turned into hiragana
        assert_eq!(read(&y, "テスト"), "てすと");
        assert_eq!(read(&y, "コーヒー"), "こーひー");
    }

    #[test]
    fn a_single_kanji_after_a_kanji_takes_its_sino_japanese_reading() {
        let y = tiny();
        assert_eq!(read(&y, "確認者"), "かくにんしゃ");
        // As a word of its own, or after a kana, it stays native
        assert_eq!(read(&y, "若者"), "わかもの");
        assert_eq!(read(&y, "の者"), "のもの");
        assert_eq!(read(&y, "者"), "もの");
    }

    #[test]
    fn unknown_kanji_are_marked() {
        let y = tiny();
        let p = y.parts("路地猫");
        assert_eq!(p.len(), 2);
        assert!(p[0].known && p[0].reading == "ろじ");
        assert!(!p[1].known);
        assert_eq!(p[1].range, "路地".len().."路地猫".len());
        assert_eq!(p[1].reading, "");
    }

    #[test]
    fn parts_cover_the_text_and_use_byte_ranges() {
        let y = tiny();
        let t = "人気の路地";
        let p = y.parts(t);
        assert_eq!(p.first().unwrap().range.start, 0);
        assert_eq!(p.last().unwrap().range.end, t.len());
        for w in p.windows(2) {
            assert_eq!(w[0].range.end, w[1].range.start);
        }
    }

    #[test]
    fn lookup_lists_the_readings_cheapest_first() {
        let y = tiny();
        let e = y.lookup("人気");
        assert_eq!(e.iter().map(|e| e.reading.as_str()).collect::<Vec<_>>(), vec!["にんき", "ひとけ"]);
        assert!(y.lookup("無い").is_empty());
    }

    #[test]
    fn reading_pack_roundtrip() {
        for s in ["ひとけ", "こーひー", "あゔぃ", "abc", "あ・い"] {
            let mut b = Vec::new();
            pack_reading(s, &mut b);
            assert_eq!(unpack_reading(&b), s);
        }
    }

    #[test]
    fn broken_files_are_refused() {
        assert!(Yomi::from_bytes(vec![0; 10]).is_err());
        let mut v = vec![0u8; 100];
        v[..8].copy_from_slice(MAGIC);
        assert!(Yomi::from_bytes(v).is_err());
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yomi-install-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn installs_a_plain_file() {
        let d = scratch("plain");
        let src = d.join("chosen.bin");
        std::fs::write(&src, tiny_bytes()).unwrap();
        let dest = install_into(&src, &d.join("out/yomi")).unwrap();
        assert_eq!(dest, d.join("out/yomi").join(FILE_NAME));
        assert_eq!(Yomi::open(&dest).unwrap().meta(), "test");
        assert!(!d.join("out/yomi").join(format!("{FILE_NAME}.part")).exists());
    }

    #[test]
    fn installs_from_a_zip_with_the_licence() {
        let d = scratch("zip");
        let src = d.join("officework-yomi-2026.12.15.zip");
        zip_of(&src, &[("pkg/officework-yomi.bin", &tiny_bytes()), ("pkg/LICENSE-mozc-dictionary.txt", b"licence"), ("pkg/../LICENSE\\..\\x", b"no")]);
        let out = d.join("out");
        install_into(&src, &out).unwrap();
        assert!(Yomi::open(&out.join(FILE_NAME)).is_ok());
        assert_eq!(std::fs::read(out.join("LICENSE-mozc-dictionary.txt")).unwrap(), b"licence");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);
    }

    #[test]
    fn a_broken_file_keeps_the_dictionary_that_is_there() {
        let d = scratch("broken");
        let good = d.join("good.bin");
        std::fs::write(&good, tiny_bytes()).unwrap();
        let out = d.join("out");
        install_into(&good, &out).unwrap();
        let before = std::fs::read(out.join(FILE_NAME)).unwrap();
        // Not a dictionary, a zip without the file, a cut file
        let text = d.join("a.txt");
        std::fs::write(&text, "hello").unwrap();
        let empty = d.join("empty.zip");
        zip_of(&empty, &[("readme.txt", b"x")]);
        let cut = d.join("cut.bin");
        std::fs::write(&cut, &tiny_bytes()[..80]).unwrap();
        for bad in [&text, &empty, &cut, &d.join("missing.bin")] {
            assert!(install_into(bad, &out).is_err(), "{}", bad.display());
        }
        assert_eq!(std::fs::read(out.join(FILE_NAME)).unwrap(), before);
    }

    /// With the real dictionary: skipped if it is not installed.
    #[test]
    fn real_dictionary_reads_a_sentence() {
        let Some(_) = global() else {
            eprintln!("the reading dictionary is not installed: skipped");
            return;
        };
        assert_eq!(reading("日本語を読む").unwrap(), "にほんごをよむ");
    }

    #[test]
    fn real_dictionary_knows_the_part_of_speech() {
        let Some(y) = global() else {
            eprintln!("the reading dictionary is not installed: skipped");
            return;
        };
        if !y.has_pos() {
            eprintln!("the installed file has no part of speech table (an older one): skipped");
            return;
        }
        let p = y.parts("事を行う");
        assert!(y.pos(p[0].left).starts_with("名詞,非自立"), "{}", y.pos(p[0].left));
    }
}

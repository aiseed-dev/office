//! Little-endian readers that never panic: a read past the end gives zero.
//! A damaged file then gives odd text, not a crash.

pub fn u8_at(d: &[u8], o: usize) -> u8 {
    d.get(o).copied().unwrap_or(0)
}
pub fn u16_at(d: &[u8], o: usize) -> u16 {
    match d.get(o..o + 2) {
        Some(b) => u16::from_le_bytes([b[0], b[1]]),
        None => 0,
    }
}
pub fn i16_at(d: &[u8], o: usize) -> i16 {
    u16_at(d, o) as i16
}
pub fn u32_at(d: &[u8], o: usize) -> u32 {
    match d.get(o..o + 4) {
        Some(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        None => 0,
    }
}
pub fn i32_at(d: &[u8], o: usize) -> i32 {
    u32_at(d, o) as i32
}
/// `d[o..o+n]`, clamped to the data.
pub fn slice(d: &[u8], o: usize, n: usize) -> &[u8] {
    let s = o.min(d.len());
    let e = o.saturating_add(n).min(d.len());
    &d[s..e]
}
/// A UTF-16LE string of `n` code units at `o`.
pub fn utf16_at(d: &[u8], o: usize, n: usize) -> String {
    let b = slice(d, o, n * 2);
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u)
}

/// XML text escape.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => o.push(c),
        }
    }
    o
}

/// A Plcf ([MS-DOC] 2.2.2): `n + 1` CPs followed by `n` data items of `cb` bytes.
/// Returns the CPs and the data slice. `lcb` is the structure's byte size.
pub fn plcf<'a>(t: &'a [u8], fc: u32, lcb: u32, cb: usize) -> (Vec<u32>, &'a [u8]) {
    let d = slice(t, fc as usize, lcb as usize);
    if d.len() < 4 {
        return (vec![], &[]);
    }
    let n = (d.len() - 4) / (4 + cb);
    let cps: Vec<u32> = (0..=n).map(|i| u32_at(d, i * 4)).collect();
    (cps, &d[(n + 1) * 4..])
}

//! Inline pictures: PICFAndOfficeArtData in the Data stream ([MS-DOC] 2.9.192 PICF,
//! 2.9.193 PICFAndOfficeArtData) holding an OfficeArt BLIP ([MS-ODRAW] 2.2.23 and later).

use super::bin::*;

pub struct Pic {
    pub ext: &'static str,
    pub bytes: Vec<u8>,
    pub cx: i64,
    pub cy: i64,
}

/// One OfficeArt record header: (recVer, recInstance, recType, recLen).
fn rec(d: &[u8], o: usize) -> (u16, u16, u16, usize) {
    let w = u16_at(d, o);
    (w & 0xF, w >> 4, u16_at(d, o + 2), u32_at(d, o + 4) as usize)
}

/// Find the first BLIP in `d[o..end]`, descending into containers.
fn find_blip(d: &[u8], mut o: usize, end: usize, wd: &[u8]) -> Option<Result<(&'static str, Vec<u8>), String>> {
    while o + 8 <= end.min(d.len()) {
        let (ver, inst, ty, len) = rec(d, o);
        let body = o + 8;
        match ty {
            0xF007 => {
                // OfficeArtFBSE: 36 bytes, the name, then the BLIP (embedded, or in the delay stream)
                let cb_name = u8_at(d, body + 33) as usize;
                let size = u32_at(d, body + 20) as usize;
                let fo = u32_at(d, body + 28) as usize;
                let b0 = body + 36 + cb_name;
                if b0 + 8 <= (body + len).min(d.len()) {
                    if let Some(r) = find_blip(d, b0, body + len, wd) {
                        return Some(r);
                    }
                } else if size > 0 && fo != 0xFFFF_FFFF {
                    if let Some(r) = find_blip(wd, fo, fo + size, wd) {
                        return Some(r);
                    }
                }
            }
            0xF01A..=0xF02A => {
                return Some(blip(d, body, ty, inst, len));
            }
            _ => {
                if ver == 0xF {
                    if let Some(r) = find_blip(d, body, body + len, wd) {
                        return Some(r);
                    }
                }
            }
        }
        o = body + len;
    }
    None
}

fn blip(d: &[u8], body: usize, ty: u16, inst: u16, len: usize) -> Result<(&'static str, Vec<u8>), String> {
    let two_uid = matches!(inst, 0x46B | 0x6E3 | 0x6E1 | 0x7A9 | 0x6E5 | 0x3D5 | 0x217 | 0x543 | 0x2A5);
    let mut p = body + 16 + if two_uid { 16 } else { 0 };
    match ty {
        0xF01D | 0xF02A => {
            p += 1;
            Ok(("jpeg", slice(d, p, body + len - p).to_vec()))
        }
        0xF01E => {
            p += 1;
            Ok(("png", slice(d, p, body + len - p).to_vec()))
        }
        0xF029 => {
            p += 1;
            Ok(("tiff", slice(d, p, body + len - p).to_vec()))
        }
        0xF01F => Err("bitmap (DIB) picture".into()),
        0xF01A | 0xF01B | 0xF01C => Err("metafile picture".into()),
        _ => Err("picture".into()),
    }
}

/// The picture at `loc` of the Data stream.
pub fn read_pic(data: &[u8], loc: usize, wd: &[u8]) -> Result<Pic, String> {
    if loc + 68 > data.len() {
        return Err("picture".into());
    }
    let lcb = u32_at(data, loc) as usize;
    let cb_header = u16_at(data, loc + 4) as usize;
    let dxa = i16_at(data, loc + 28) as i64;
    let dya = i16_at(data, loc + 30) as i64;
    let mx = u16_at(data, loc + 32) as i64;
    let my = u16_at(data, loc + 34) as i64;
    let mm = u16_at(data, loc + 6);
    let mut p = loc + cb_header;
    if mm == 0x66 {
        // the picture has a name (cchPicName, then the name)
        p += 1 + u8_at(data, p) as usize;
    }
    let end = (loc + lcb).min(data.len());
    match find_blip(data, p, end, wd) {
        Some(Ok((ext, bytes))) => Ok(Pic { ext, bytes, cx: dxa * mx / 1000 * 635, cy: dya * my / 1000 * 635 }),
        Some(Err(e)) => Err(e),
        None => Err("picture".into()),
    }
}

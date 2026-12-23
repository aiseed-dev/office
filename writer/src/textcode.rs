//! Text files in Shift_JIS (`.txt`, `.md`, `.adoc` and the other plain text files).
//!
//! Text files of older Windows programs are often in Shift_JIS (code page 932). Such a file is
//! read as what it is and saved in Shift_JIS again. A line that was not changed keeps its bytes:
//! code page 932 has some characters twice, so writing the character again may give the other code.
//!
//! When the text holds a character that Shift_JIS does not have, the save waits and asks whether
//! to write UTF-8. Nothing is ever written as `?` or as a character reference.
//!
//! A file that is neither in UTF-8 nor in Shift_JIS is not opened.

use super::*;
use crate::doc::{is_md_ext, is_native_ext, is_plain_ext};
use std::collections::HashMap;

/// What is remembered of a file read from Shift_JIS
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sjis {
    /// The lines whose characters would be written with other codes, with their bytes
    kept: HashMap<String, Vec<u8>>,
}

/// Whether the extension names a file that is saved as text
pub(crate) fn is_text_ext(e: &str) -> bool {
    is_native_ext(e) || is_md_ext(e) || is_plain_ext(e)
}

/// The text of a file, and what to remember when it was in Shift_JIS. None: neither UTF-8 nor
/// Shift_JIS.
pub(crate) fn read(bytes: &[u8]) -> Option<(String, Option<Sjis>)> {
    if let Ok(t) = std::str::from_utf8(bytes) {
        return Some((t.to_string(), None));
    }
    // Without the look at the mark at the head: that reads a UTF-16 file as UTF-16
    let (text, bad) = encoding_rs::SHIFT_JIS.decode_without_bom_handling(bytes);
    if bad {
        return None;
    }
    let mut kept = HashMap::new();
    // The byte of a line end is never the second byte of a Shift_JIS character
    for (line, raw) in text.split('\n').zip(bytes.split(|b| *b == b'\n')) {
        if encode_line(line).as_deref() != Some(raw) {
            kept.insert(line.to_string(), raw.to_vec());
        }
    }
    Some((text.into_owned(), Some(Sjis { kept })))
}

/// The same character of JIS X 0208 has two Unicode characters, depending on the system: the
/// input methods of Linux and Mac give the left one, code page 932 the right one.
fn cp932_char(c: char) -> char {
    match c {
        '\u{301C}' => '\u{FF5E}', // wave dash
        '\u{2212}' => '\u{FF0D}', // minus sign
        '\u{2016}' => '\u{2225}', // double vertical line
        '\u{2014}' => '\u{2015}', // em dash
        '\u{00A2}' => '\u{FFE0}', // cent sign
        '\u{00A3}' => '\u{FFE1}', // pound sign
        '\u{00AC}' => '\u{FFE2}', // not sign
        c => c,
    }
}

/// The line in Shift_JIS, or None when it has a character that Shift_JIS does not have. The bytes
/// are read back, because the encoder writes a few characters (the yen sign) as another one.
fn encode_line(line: &str) -> Option<Vec<u8>> {
    let line: String = line.chars().map(cp932_char).collect();
    let (out, _, bad) = encoding_rs::SHIFT_JIS.encode(&line);
    let (back, _) = encoding_rs::SHIFT_JIS.decode_without_bom_handling(&out);
    (!bad && back == line.as_str()).then(|| out.into_owned())
}

/// The text in Shift_JIS, or the characters that Shift_JIS does not have
pub(crate) fn encode(text: &str, sjis: &Sjis) -> Result<Vec<u8>, Vec<char>> {
    let mut out = Vec::with_capacity(text.len());
    let mut missing: Vec<char> = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push(b'\n');
        }
        if let Some(raw) = sjis.kept.get(line) {
            out.extend_from_slice(raw);
        } else if let Some(b) = encode_line(line) {
            out.extend_from_slice(&b);
        } else {
            for c in line.chars() {
                if encode_line(c.encode_utf8(&mut [0; 4])).is_none() && !missing.contains(&c) {
                    missing.push(c);
                }
            }
        }
    }
    if missing.is_empty() { Ok(out) } else { Err(missing) }
}

impl Writer {
    /// The bytes a text file is saved with: Shift_JIS when the document was read from it and the
    /// kind of the file stays the same, else UTF-8. When a character does not fit, the question
    /// is shown and the save fails with the reason.
    pub(crate) fn text_bytes(&mut self, p: &std::path::Path, text: &str) -> Result<Vec<u8>, String> {
        let ext = |q: &std::path::Path| q.extension().map(|e| e.to_ascii_lowercase());
        let same_kind = self.path.as_deref().is_some_and(|q| ext(q) == ext(p));
        let Some(sjis) = self.sjis.as_ref().filter(|_| same_kind) else {
            return Ok(text.as_bytes().to_vec());
        };
        encode(text, sjis).map_err(|missing| {
            let mut list: String = missing.iter().take(20).map(|c| c.to_string()).collect::<Vec<_>>().join(" ");
            if missing.len() > 20 {
                list.push_str(" …");
            }
            self.ask(ui::tf!("sjis_ask_utf8", list), MsgYes::SaveUtf8(p.to_path_buf()));
            ui::tf!("sjis_missing", list).to_string()
        })
    }

    /// The answer Yes: the file is saved in UTF-8, from now on too
    pub(crate) fn save_as_utf8(&mut self, p: PathBuf) {
        self.sjis = None;
        self.save_to(p);
    }

    /// Tells that the file is in Shift_JIS, after an open
    pub(crate) fn say_sjis(&mut self, p: &std::path::Path) {
        if self.sjis.is_some() && self.path.as_deref() == Some(p) && self.locked_by.is_none() {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            self.status = ui::tf!("code_not_utf8", name).into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sj(t: &str) -> Vec<u8> {
        encoding_rs::SHIFT_JIS.encode(t).0.into_owned()
    }

    #[test]
    fn a_line_that_is_not_changed_keeps_its_bytes() {
        // 0x879B and 0x81BE are the same character, and 0xED40 and 0xFA5C
        let mut raw = sj("見積書\r\n");
        raw.extend_from_slice(&[0x87, 0x9B, 0xED, 0x40, b'\r', b'\n']);
        raw.extend_from_slice(&sj("終わり"));
        let (text, sjis) = read(&raw).unwrap();
        let sjis = sjis.unwrap();
        assert_eq!(sjis.kept.len(), 1);
        assert_eq!(encode(&text, &sjis).unwrap(), raw);
        let changed = encode(&text.replace("見積書", "請求書"), &sjis).unwrap();
        assert_eq!(&changed[..6], &sj("請求書")[..]);
        assert_eq!(&changed[6..], &raw[6..]);
    }

    #[test]
    fn a_character_outside_shift_jis_is_named() {
        let (_, sjis) = read(&sj("あ")).unwrap();
        let sjis = sjis.unwrap();
        assert_eq!(encode("あ😀い😀\n¥", &sjis), Err(vec!['😀', '¥']));
        // What the input methods of Linux give for the same characters of JIS
        assert_eq!(encode("〜−", &sjis).unwrap(), vec![0x81, 0x60, 0x81, 0x7C]);
    }

    #[test]
    fn utf8_stays_and_other_codes_are_refused() {
        assert_eq!(read("\u{feff}題".as_bytes()), Some(("\u{feff}題".to_string(), None)));
        assert_eq!(read(&[0xFF, 0xFE, 0x42, 0x30]), None);
    }

    /// The three kinds of text files: saving without a change gives the same bytes, an edit is
    /// written in Shift_JIS, and a character that does not fit asks first.
    #[gpui::test]
    fn a_shift_jis_file_is_saved_as_it_was(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("textcode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, code, src) in [
            ("a.txt", false, "見積書\r\n\r\n  合計 1,000円\r\n"),
            ("a.md", false, "# 見積書\r\n\r\n合計は **1,000円** です。\r\n"),
            ("a.adoc", false, "= 見積書\n\n合計は *1,000円* です。\n"),
            ("b.adoc", true, "= 見積書\r\n\r\n合計は *1,000円* です。\r\n"),
        ] {
            let p = dir.join(name);
            let raw = sj(src);
            std::fs::write(&p, &raw).unwrap();
            let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
            w.update(cx, |this, _cx| {
                this.code_open = code;
                this.open(p.clone());
                assert!(this.doc.body_text().contains("見積書"), "{name}: {}", this.doc.body_text());
                assert!(this.status.contains("Shift_JIS"), "{name}: {}", this.status);
                this.save_to(p.clone());
                assert_eq!(std::fs::read(&p).unwrap(), raw, "{name}: {}", this.status);
                // An edit
                let at = this.doc.body_text().find("合計").unwrap();
                this.ed.move_to(at, false);
                crate::handler::replace(this, None, "御");
                this.save_to(p.clone());
                let now = std::fs::read(&p).unwrap();
                assert_eq!(now, sj(&src.replace("合計", "御合計")), "{name}");
                // A character that Shift_JIS does not have: nothing is written before the answer
                crate::handler::replace(this, None, "😀");
                this.save_to(p.clone());
                assert_eq!(std::fs::read(&p).unwrap(), now, "{name}");
                assert!(this.msg_box.as_deref().is_some_and(|m| m.contains('😀')), "{name}");
                assert!(this.dirty, "{name}");
                this.close_msg();
                assert_eq!(std::fs::read(&p).unwrap(), now, "{name}");
                this.save_to(p.clone());
                this.answer_msg(true);
                let text = String::from_utf8(std::fs::read(&p).unwrap()).unwrap();
                assert!(text.contains("御😀合計"), "{name}: {text}");
                assert!(!this.dirty, "{name}");
                // The next file does not take over the text code
                std::fs::write(&p, src).unwrap();
                this.open(p.clone());
                this.save_to(p.clone());
                assert_eq!(std::fs::read(&p).unwrap(), src.as_bytes(), "{name}");
            });
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_file_in_another_code_is_not_opened(cx: &mut gpui::TestAppContext) {
        let p = std::env::temp_dir().join(format!("textcode-{}.txt", std::process::id()));
        std::fs::write(&p, [0xFF, 0xFE, 0x42, 0x30]).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(p.clone());
            assert!(this.path.is_none());
            assert!(!this.status.is_empty());
        });
        let _ = std::fs::remove_file(&p);
    }
}

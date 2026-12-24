//! The HTML that another program put on the clipboard beside its plain text. GPUI gives only the
//! text and the pictures of the clipboard, so this asks the X server itself. On Wayland the
//! desktop keeps the clipboard of XWayland the same as its own (GNOME and KDE do).
//!
//! Windows and the Mac are not done yet: there a paste reads the plain text as before.

/// The HTML of the clipboard, when its plain text is `text`. The comparison keeps an old clipboard
/// of the X server from being pasted
#[cfg(not(target_os = "linux"))]
pub fn read(_text: &str) -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
pub fn read(text: &str) -> Option<String> {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        return None;
    }
    let mut x = x11::Reader::new()?;
    // The kinds are asked first: a program that has no HTML is not asked for anything else
    if !x.kinds()?.contains(&x.atoms.html) {
        return None;
    }
    let plain = String::from_utf8(x.get(x.atoms.utf8)?).ok()?;
    let same = |t: &str| t.replace("\r\n", "\n").trim_end_matches(['\n', '\0']).to_string();
    if same(&plain) != same(text) {
        return None;
    }
    x.get(x.atoms.html).map(|b| decode(&b))
}

/// The bytes as text: browsers of old gave UTF-16
#[cfg(any(target_os = "linux", test))]
fn decode(b: &[u8]) -> String {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    let t = match b {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [_, 0, ..] => wide(b, u16::from_le_bytes),
        _ => String::from_utf8_lossy(b).into_owned(),
    };
    t.trim_end_matches('\0').to_string()
}

#[cfg(target_os = "linux")]
mod x11 {
    use std::time::{Duration, Instant};
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, WindowClass};
    use x11rb::protocol::Event;
    use x11rb::rust_connection::RustConnection;

    x11rb::atom_manager! {
        pub Atoms: AtomsCookie {
            clipboard: b"CLIPBOARD".as_slice(),
            targets: b"TARGETS".as_slice(),
            html: b"text/html".as_slice(),
            utf8: b"UTF8_STRING".as_slice(),
            incr: b"INCR".as_slice(),
            place: b"AISEED_OFFICE_PASTE".as_slice(),
        }
    }

    /// The owner of the clipboard answers at once or not at all
    const WAIT: Duration = Duration::from_millis(700);
    /// A larger clipboard is not read
    const MAX: usize = 32 << 20;

    pub struct Reader {
        conn: RustConnection,
        win: u32,
        pub atoms: Atoms,
    }

    impl Reader {
        pub fn new() -> Option<Reader> {
            let (conn, screen) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots.get(screen)?.root;
            let win = conn.generate_id().ok()?;
            let aux = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
            conn.create_window(0, win, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux).ok()?;
            let atoms = Atoms::new(&conn).ok()?.reply().ok()?;
            Some(Reader { conn, win, atoms })
        }

        pub fn kinds(&mut self) -> Option<Vec<u32>> {
            Some(self.get(self.atoms.targets)?.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect())
        }

        /// The clipboard as `kind`
        pub fn get(&mut self, kind: u32) -> Option<Vec<u8>> {
            let a = self.atoms;
            self.conn.delete_property(self.win, a.place).ok()?;
            self.conn.convert_selection(self.win, a.clipboard, kind, a.place, x11rb::CURRENT_TIME).ok()?;
            self.conn.flush().ok()?;
            self.wait(|e| match e {
                Event::SelectionNotify(n) if n.target == kind => Some(n.property != x11rb::NONE),
                _ => None,
            })?
            .then_some(())?;
            let (form, first) = self.take()?;
            if form != a.incr {
                return Some(first);
            }
            // A large clipboard comes in parts; an empty part ends it
            let mut out = Vec::new();
            loop {
                let place = a.place;
                self.wait(|e| matches!(e, Event::PropertyNotify(p) if p.atom == place && p.state == Property::NEW_VALUE).then_some(()))?;
                let (_, part) = self.take()?;
                if part.is_empty() {
                    return Some(out);
                }
                out.extend(part);
                if out.len() > MAX {
                    return None;
                }
            }
        }

        fn take(&self) -> Option<(u32, Vec<u8>)> {
            let r = self.conn.get_property(true, self.win, self.atoms.place, AtomEnum::ANY, 0, (MAX / 4) as u32).ok()?.reply().ok()?;
            Some((r.type_, r.value))
        }

        fn wait<T>(&self, mut f: impl FnMut(&Event) -> Option<T>) -> Option<T> {
            let end = Instant::now() + WAIT;
            while Instant::now() < end {
                match self.conn.poll_for_event().ok()? {
                    Some(e) => {
                        if let Some(t) = f(&e) {
                            return Some(t);
                        }
                    }
                    None => std::thread::sleep(Duration::from_millis(2)),
                }
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bytes_are_read_as_utf8_or_utf16() {
        assert_eq!(super::decode("<b>表</b>".as_bytes()), "<b>表</b>");
        let wide: Vec<u8> = "<b>表</b>".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(super::decode(&wide), "<b>表</b>");
        assert_eq!(super::decode(&[&[0xff, 0xfe][..], &wide].concat()), "<b>表</b>");
    }

    /// Prints the HTML of the clipboard of `DISPLAY`: for a look at what a program gives
    #[test]
    #[ignore]
    #[cfg(target_os = "linux")]
    fn show_the_clipboard() {
        let mut x = super::x11::Reader::new().expect("no X server");
        let text = x.get(x.atoms.utf8).map(|b| super::decode(&b)).expect("no text on the clipboard");
        println!("TEXT\n{text}\nHTML\n{}", super::read(&text).unwrap_or_default());
    }
}

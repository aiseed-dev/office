//! **The client side of Flet's protocol** (DESIGN "検討: officework を Flet の
//! 画面側にする", 2026-10-17; the rules are copied in
//! docs/design/flet-client.ja.adoc).
//!
//! A Flet program (`ft.run(main)`) starts a client and talks to it over a
//! socket: it registers, receives the control tree as patches, sends events
//! and property updates, and answers method calls. This crate is that
//! client without the drawing: [`msgpack`] reads and writes the values,
//! [`wire`] the packets, [`message`] the seven kinds of message, [`tree`]
//! keeps the controls and applies the patches, and [`client`] ties them to
//! a socket. What a control looks like on screen is decided elsewhere, by
//! the gpui side, which reads the tree.
//!
//! Nothing here depends on gpui, the same wall as `face`.

pub mod client;
pub mod material_icons;
pub mod message;
pub mod msgpack;
pub mod tree;
pub mod wire;

pub use client::{Client, Incoming, Sender};
pub use message::{Action, Message};
pub use msgpack::Value;
pub use tree::{Control, ControlId, Prop, Tree};

/// Flutter's Material Icons font (CC BY 4.0, Google; fonts/README.md)
pub const MATERIAL_ICONS_FONT: &[u8] = include_bytes!("../fonts/MaterialIcons-Regular.otf");

/// The font family name of [`MATERIAL_ICONS_FONT`]
pub const MATERIAL_ICONS_FAMILY: &str = "Material Icons";

/// The character of an icon Flet sends as `set << 16 | index`
/// (`flet_core_extension.dart`, `createIconData`). Only set 1, Material, is
/// known; set 2 is Cupertino, whose font is not carried.
pub fn icon_char(code: i64) -> Option<char> {
    let set = (code >> 16) & 0xFF;
    let index = (code & 0xFFFF) as usize;
    if set != 1 {
        return None;
    }
    material_icons::MATERIAL.get(index).and_then(|c| char::from_u32(*c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_icons_by_flets_numbers() {
        // ft.Icons.ADD is 65604 and ft.Icons.SAVE 72025 in Flet 1.0.4;
        // Flutter's Icons.add is U+E047 and Icons.save U+E550
        assert_eq!(icon_char(65604), Some('\u{e047}'));
        assert_eq!(icon_char(72025), Some('\u{e550}'));
        assert_eq!(icon_char(2 << 16), None);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Mega Drive keyboard host mapping — US scan positions and the Mega Anser Ten Key Pad matrix.
//!
//! # Used in
//!
//! Host-side input translation for the Mega Drive attachments modelled in `top-io`'s keyboard header.
//!
//! # Overview
//!
//! US key positions (wire scan codes, not ASCII) for the documented Saturn-adapter layout, and the Ten Key Pad
//! wire-bit matrix. No text/IME conversion. The Ten Key Pad reads ten byte pairs with TH low (low nibble with
//! TR high, high nibble with TR low), keys active high, unlisted bits zero (single-source).
//!
//! # Register / port map
//!
//!
//!```text
//! High | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | A | B | C | D | E | F
//! 0 | — | F9 | — | F5 | F3 | F1 | F2 | F12 | — | F10 | F8 | F6 | F4 | Tab | Grave | —
//! 1 | — | LAlt | LShift | — | LCtrl | Q | 1 | RAlt | RCtrl | KP Enter | Z | S | A | W | 2 | LGUI
//! 2 | — | C | X | D | E | 4 | 3 | RGUI | — | Space | V | F | T | R | 5 | Menu
//! 3 | — | N | B | H | G | Y | 6 | — | — | — | M | J | U | 7 | 8 | —
//! 4 | — | Comma | K | I | O | 0 | 9 | — | — | Period | Slash | L | Semicolon | P | Minus | —
//! 5 | — | Quote | — | — | LBracket | Equals | — | — | Cap | RShift | Enter | RBracket | — | Backslash | — | —
//! 6 | — | — | — | — | — | — | Backspace | — | — | KP1 | — | KP4 | KP7 | — | — | —
//! 7 | KP0 | KP Dot | KP2 | KP5 | KP6 | KP8 | Esc | Num | F11 | KP Plus | KP3 | KP Minus | KP Multiply | KP9 | Scroll | —
//! 8 | KP Divide | Insert | Pause | F7 | Print Screen | Delete | Left | Home | End | Up | Down | Page Up | Page Down | Right | — | —
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Scan-code conventions.**
//!
//! Each row covers 16 values, indexed by the column heading. A dash is unassigned in this table. Cap/Num/Scroll below are physical lock keys. The bytes are key positions and differ from ASCII. \[1\] Scancode list (`single-source`).
//!
//!
//!```text
//! High | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | A | B | C | D | E | F
//! 0 | — | F9 | — | F5 | F3 | F1 | F2 | F12 | — | F10 | F8 | F6 | F4 | Tab | Grave | —
//! 1 | — | LAlt | LShift | — | LCtrl | Q | 1 | RAlt | RCtrl | KP Enter | Z | S | A | W | 2 | LGUI
//! 2 | — | C | X | D | E | 4 | 3 | RGUI | — | Space | V | F | T | R | 5 | Menu
//! 3 | — | N | B | H | G | Y | 6 | — | — | — | M | J | U | 7 | 8 | —
//! 4 | — | Comma | K | I | O | 0 | 9 | — | — | Period | Slash | L | Semicolon | P | Minus | —
//! 5 | — | Quote | — | — | LBracket | Equals | — | — | Cap | RShift | Enter | RBracket | — | Backslash | — | —
//! 6 | — | — | — | — | — | — | Backspace | — | — | KP1 | — | KP4 | KP7 | — | — | —
//! 7 | KP0 | KP Dot | KP2 | KP5 | KP6 | KP8 | Esc | Num | F11 | KP Plus | KP3 | KP Minus | KP Multiply | KP9 | Scroll | —
//! 8 | KP Divide | Insert | Pause | F7 | Print Screen | Delete | Left | Home | End | Up | Down | Page Up | Page Down | Right | — | —
//!```
//!
//!
//! # Known unknowns
//!
//! - [U-0172] — keyboard variants beyond the documented US layout.
//!
//! # References
//!
//! 1. Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
//!
//! 2. [Plutiedev Ten Key Pad](https://plutiedev.com/ten-key-pad).
//!
//! [U-0172]: archived source

/// (wire bit, label, default USB usage, libretro key) from the Ten Key Pad matrix in crates/top-io/src/lib.rs.
pub const TEN_KEYS: &[(u16, &str, u16, u32)] = &[
    (7, "Delete", 0x2a, 8),
    (6, "Cancel", 0x29, 27),
    (23, "Previous", 0x4b, 280),
    (21, "Kanji conversion", 0x3a, 282),
    (31, "Execute", 0x28, 13),
    (30, "Kana / Kanji", 0x3b, 283),
    (28, "Disconnect", 0x3c, 284),
    (32, "0", 0x27, 48),
    (33, "1", 0x1e, 49),
    (34, "2", 0x1f, 50),
    (35, "3", 0x20, 51),
    (36, "4", 0x21, 52),
    (37, "5", 0x22, 53),
    (38, "6", 0x23, 54),
    (39, "7", 0x24, 55),
    (40, "8", 0x25, 56),
    (41, "9", 0x26, 57),
    (47, "#", 0x56, 269),
    (51, "Next", 0x4e, 281),
    (48, "*", 0x55, 268),
    (58, "Up", 0x52, 273),
    (57, "Right", 0x4f, 275),
    (79, "Down", 0x51, 274),
    (72, "Left", 0x50, 276),
];

/// (sensor bit, label, default USB usage, libretro joypad ID) of the Activator ring. Sensor numbers
/// are in `crates/top-io/src/activator.rs`. High beams use the number row with low beams under them;
/// on a joypad the high beams take the buttons their panels stand for in 3-button mode.
pub const ACTIVATOR: &[(u16, &str, u16, u32)] = &[
    (0, "Panel 1 low beam", 0x14, 10),
    (1, "Panel 1 high beam", 0x1e, 4),
    (2, "Panel 2 low beam", 0x1a, 11),
    (3, "Panel 2 high beam", 0x1f, 0),
    (4, "Panel 3 low beam", 0x08, 2),
    (5, "Panel 3 high beam", 0x20, 7),
    (6, "Panel 4 low beam", 0x15, 3),
    (7, "Panel 4 high beam", 0x21, 1),
    (8, "Panel 5 low beam", 0x17, 12),
    (9, "Panel 5 high beam", 0x22, 5),
    (10, "Panel 6 low beam", 0x1c, 13),
    (11, "Panel 6 high beam", 0x23, 9),
    (12, "Panel 7 low beam", 0x18, 14),
    (13, "Panel 7 high beam", 0x24, 6),
    (14, "Panel 8 low beam", 0x0c, 15),
    (15, "Panel 8 high beam", 0x25, 8),
];

/// Each tuple holds the USB HID usage, libretro key symbol and Saturn scan code.
pub const SATURN_KEYS: &[(u16, u32, u8)] = &[
    (0x04, 97, 0x1c),
    (0x05, 98, 0x32),
    (0x06, 99, 0x21),
    (0x07, 100, 0x23),
    (0x08, 101, 0x24),
    (0x09, 102, 0x2b),
    (0x0a, 103, 0x34),
    (0x0b, 104, 0x33),
    (0x0c, 105, 0x43),
    (0x0d, 106, 0x3b),
    (0x0e, 107, 0x42),
    (0x0f, 108, 0x4b),
    (0x10, 109, 0x3a),
    (0x11, 110, 0x31),
    (0x12, 111, 0x44),
    (0x13, 112, 0x4d),
    (0x14, 113, 0x15),
    (0x15, 114, 0x2d),
    (0x16, 115, 0x1b),
    (0x17, 116, 0x2c),
    (0x18, 117, 0x3c),
    (0x19, 118, 0x2a),
    (0x1a, 119, 0x1d),
    (0x1b, 120, 0x22),
    (0x1c, 121, 0x35),
    (0x1d, 122, 0x1a),
    (0x1e, 49, 0x16),
    (0x1f, 50, 0x1e),
    (0x20, 51, 0x26),
    (0x21, 52, 0x25),
    (0x22, 53, 0x2e),
    (0x23, 54, 0x36),
    (0x24, 55, 0x3d),
    (0x25, 56, 0x3e),
    (0x26, 57, 0x46),
    (0x27, 48, 0x45),
    (0x28, 13, 0x5a),
    (0x29, 27, 0x76),
    (0x2a, 8, 0x66),
    (0x2b, 9, 0x0d),
    (0x2c, 32, 0x29),
    (0x2d, 45, 0x4e),
    (0x2e, 61, 0x55),
    (0x2f, 91, 0x54),
    (0x30, 93, 0x5b),
    (0x31, 92, 0x5d),
    (0x33, 59, 0x4c),
    (0x34, 39, 0x51),
    (0x35, 96, 0x0e),
    (0x36, 44, 0x41),
    (0x37, 46, 0x49),
    (0x38, 47, 0x4a),
    (0x39, 301, 0x58),
    (0x3a, 282, 0x05),
    (0x3b, 283, 0x06),
    (0x3c, 284, 0x04),
    (0x3d, 285, 0x0c),
    (0x3e, 286, 0x03),
    (0x3f, 287, 0x0b),
    (0x40, 288, 0x83),
    (0x41, 289, 0x0a),
    (0x42, 290, 0x01),
    (0x43, 291, 0x09),
    (0x44, 292, 0x78),
    (0x45, 293, 0x07),
    (0x46, 316, 0x84),
    (0x47, 302, 0x7e),
    (0x48, 19, 0x82),
    (0x49, 277, 0x81),
    (0x4a, 278, 0x87),
    (0x4b, 280, 0x8b),
    (0x4c, 127, 0x85),
    (0x4d, 279, 0x88),
    (0x4e, 281, 0x8c),
    (0x4f, 275, 0x8d),
    (0x50, 276, 0x86),
    (0x51, 274, 0x8a),
    (0x52, 273, 0x89),
    (0x53, 300, 0x77),
    (0x54, 267, 0x80),
    (0x55, 268, 0x7c),
    (0x56, 269, 0x7b),
    (0x57, 270, 0x79),
    (0x58, 271, 0x19),
    (0x59, 257, 0x69),
    (0x5a, 258, 0x72),
    (0x5b, 259, 0x7a),
    (0x5c, 260, 0x6b),
    (0x5d, 261, 0x73),
    (0x5e, 262, 0x74),
    (0x5f, 263, 0x6c),
    (0x60, 264, 0x75),
    (0x61, 265, 0x7d),
    (0x62, 256, 0x70),
    (0x63, 266, 0x71),
    (0x65, 319, 0x2f),
    (0xe0, 306, 0x14),
    (0xe1, 304, 0x12),
    (0xe2, 308, 0x11),
    // System keys have no host default (ADR-0067 §4.2 H7, §11 Q4); the player
    // may bind another key to them.
    (0, 311, 0x1f),
    (0xe4, 305, 0x18),
    (0xe5, 303, 0x59),
    (0xe6, 307, 0x17),
    (0, 312, 0x27),
];

#[must_use]
pub fn saturn_code(usage: u16) -> Option<u8> {
    (usage != 0)
        .then(|| {
            SATURN_KEYS
                .iter()
                .find(|&&(hid, _, _)| hid == usage)
                .map(|&(_, _, code)| code)
        })
        .flatten()
}

#[must_use]
pub fn saturn_retro_code(symbol: u32) -> Option<u8> {
    SATURN_KEYS
        .iter()
        .find(|&&(_, key, _)| key == symbol)
        .map(|&(_, _, code)| code)
}

/// Deliver a mapped key position on either MD homebrew keyboard adapter.
/// The shared key ID is the Saturn position in the table above. PS/2 uses
/// the set-2 sequences documented in the keyboard section of crates/top-io/src/lib.rs.
/// # Errors
/// Returns the host event sink's first refusal.
pub fn send_key<E>(
    port: u32,
    ps2: bool,
    code: u8,
    down: bool,
    mut send: impl FnMut(crate::HostEventKind) -> Result<(), E>,
) -> Result<(), E> {
    if !ps2 {
        return send(crate::HostEventKind::SaturnKey { port, code, down });
    }
    send_set2(code, down, |byte| {
        send(crate::HostEventKind::Ps2Byte { port, byte })
    })
}

/// Deliver one atomic XBAND key event using the same Set 2 translation.
/// # Errors
/// Returns the host event sink's refusal.
pub fn send_xband_key<E>(
    port: u32,
    code: u8,
    down: bool,
    mut send: impl FnMut(crate::HostEventKind) -> Result<(), E>,
) -> Result<(), E> {
    let mut scan = [0; 8];
    let mut len = 0;
    send_set2(code, down, |byte| {
        scan[len] = byte;
        len += 1;
        Ok::<(), E>(())
    })?;
    if len == 0 {
        return Ok(());
    }
    send(crate::HostEventKind::XbandKey { port, scan })
}

fn send_set2<E>(code: u8, down: bool, mut byte: impl FnMut(u8) -> Result<(), E>) -> Result<(), E> {
    let special: Option<&[u8]> = match (code, down) {
        (0x82, true) => Some(&[0xe1, 0x14, 0x77, 0xe1, 0xf0, 0x14, 0xf0, 0x77]),
        (0x82, false) => Some(&[]),
        (0x84, true) => Some(&[0xe0, 0x12, 0xe0, 0x7c]),
        (0x84, false) => Some(&[0xe0, 0xf0, 0x7c, 0xe0, 0xf0, 0x12]),
        _ => None,
    };
    if let Some(sequence) = special {
        return sequence.iter().copied().try_for_each(byte);
    }
    let extended = match code {
        0x17 => Some(0x11),
        0x18 => Some(0x14),
        0x19 => Some(0x5a),
        0x1f | 0x27 | 0x2f => Some(code),
        0x80 => Some(0x4a),
        0x81 => Some(0x70),
        0x85 => Some(0x71),
        0x86 => Some(0x6b),
        0x87 => Some(0x6c),
        0x88 => Some(0x69),
        0x89 => Some(0x75),
        0x8a => Some(0x72),
        0x8b => Some(0x7d),
        0x8c => Some(0x7a),
        0x8d => Some(0x74),
        _ => None,
    };
    if extended.is_some() {
        byte(0xe0)?;
    }
    if !down {
        byte(0xf0)?;
    }
    byte(extended.unwrap_or(code))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ps2_make_and_break_emit_the_complete_set_two_sequences() {
        for (code, down, expected) in [
            (0x1c, true, &[0x1c][..]),
            (0x1c, false, &[0xf0, 0x1c]),
            (0x89, false, &[0xe0, 0xf0, 0x75]),
            (0x82, false, &[]),
            (0x84, true, &[0xe0, 0x12, 0xe0, 0x7c]),
        ] {
            let mut bytes = alloc::vec::Vec::new();
            send_key(1, true, code, down, |event| {
                let crate::HostEventKind::Ps2Byte { port: 1, byte } = event else {
                    panic!("expected PS/2 data on port 2")
                };
                bytes.push(byte);
                Ok::<_, ()>(())
            })
            .unwrap();
            assert_eq!(bytes, expected);
        }
    }

    #[test]
    fn documented_positions_are_unique_and_both_hosts_agree() {
        for (i, &(hid, retro, code)) in SATURN_KEYS.iter().enumerate() {
            if hid != 0 {
                assert_eq!(saturn_code(hid), Some(code));
            }
            assert_eq!(saturn_retro_code(retro), Some(code));
            assert!(
                !SATURN_KEYS[..i]
                    .iter()
                    .any(|&(h, r, c)| (hid != 0 && h == hid) || r == retro || c == code)
            );
        }
        assert_eq!(saturn_code(0), None);
        assert_eq!(saturn_code(0xe3), None);
        assert_eq!(saturn_code(0xe7), None);
        assert_eq!(saturn_retro_code(311), Some(0x1f));
        assert_eq!(saturn_retro_code(312), Some(0x27));
        assert_eq!(saturn_code(0x04), Some(0x1c));
        assert_eq!(saturn_code(0x52), Some(0x89));
        assert_eq!(saturn_code(0xff), None);
    }
}

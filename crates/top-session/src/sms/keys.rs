// SPDX-License-Identifier: MPL-2.0
//! The keyboard of the Sega SC-3000 as data (ADR-0067 §10).
//!
//! Answered from [`PortSet::keys`](top_host_api::PortSet::keys) on
//! [`DevicePath::CONSOLE`](top_host_api::DevicePath::CONSOLE) for SC-3000
//! boards and driven by [`HostEventKind::Keys`](top_host_api::HostEventKind::Keys).
//! Legacy recordings carrying [`HostEventKind::ScKeyboard`](top_host_api::HostEventKind::ScKeyboard)
//! remain accepted in [`super`].
//!
//! Key codes match the 8255A PPI matrix coordinates (`row * 16 + bit`) of
//! `crates/top-sms/src/io.rs` (`ScContact`), plus `$70` for the separate NMI
//! RESET switch.

use top_host_api::{
    DeviceKeys,
    controls::Hint,
    keys::{Cap, KeySize, KeySpec, Stroke},
};

/// The code of the separate SC-3000 RESET (NMI) key, matching legacy bindings.
pub const SC_RESET: u8 = 0x70;

const SHIFT: u8 = 0x6b;
const CTRL: u8 = 0x6a;
const GRAPH: u8 = 0x69;
const FUNC: u8 = 0x5b;

const fn cap(mark: &'static str, code: u8, width: u8) -> Cap {
    Cap::Key { mark, code, width }
}

const fn key(code: u8, name: &'static str, label: &'static str, usage: u16) -> KeySpec {
    KeySpec {
        code,
        key: name,
        label,
        usage: [usage, 0],
        hint: Hint::None,
        quick: false,
        modifier: false,
    }
}

const fn modifier(code: u8, name: &'static str, label: &'static str, usage: [u16; 2]) -> KeySpec {
    KeySpec {
        code,
        key: name,
        label,
        usage,
        hint: Hint::None,
        quick: false,
        modifier: true,
    }
}

const fn plain(character: char, code: u8) -> Stroke {
    Stroke {
        character,
        code,
        with: None,
    }
}

const fn shifted(character: char, code: u8) -> Stroke {
    Stroke {
        character,
        code,
        with: Some(SHIFT),
    }
}

/// The 62 matrix contacts and RESET of the Sega SC-3000 keyboard.
pub const SC_KEYBOARD: DeviceKeys = DeviceKeys {
    key: "sc-keyboard",
    size: KeySize::Wide,
    rows: &[
        &[
            cap("1", 0x00, 4),
            cap("2", 0x10, 4),
            cap("3", 0x20, 4),
            cap("4", 0x30, 4),
            cap("5", 0x40, 4),
            cap("6", 0x50, 4),
            cap("7", 0x60, 4),
            cap("8", 0x08, 4),
            cap("9", 0x18, 4),
            cap("0", 0x28, 4),
            cap("-", 0x38, 4),
            cap("^", 0x48, 4),
            cap("¥", 0x58, 4),
            cap("DEL", 0x34, 5),
            cap("CLR", 0x24, 5),
            cap("BRK", 0x68, 5),
        ],
        &[
            cap("FUNC", FUNC, 5),
            cap("Q", 0x01, 4),
            cap("W", 0x11, 4),
            cap("E", 0x21, 4),
            cap("R", 0x31, 4),
            cap("T", 0x41, 4),
            cap("Y", 0x51, 4),
            cap("U", 0x61, 4),
            cap("I", 0x07, 4),
            cap("O", 0x17, 4),
            cap("P", 0x27, 4),
            cap("@", 0x37, 4),
            cap("[", 0x47, 4),
            cap("CR", 0x56, 6),
            cap("RST", SC_RESET, 5),
        ],
        &[
            cap("CTRL", CTRL, 6),
            cap("A", 0x02, 4),
            cap("S", 0x12, 4),
            cap("D", 0x22, 4),
            cap("F", 0x32, 4),
            cap("G", 0x42, 4),
            cap("H", 0x52, 4),
            cap("J", 0x62, 4),
            cap("K", 0x06, 4),
            cap("L", 0x16, 4),
            cap(";", 0x26, 4),
            cap(":", 0x36, 4),
            cap("]", 0x46, 4),
            cap("↑", 0x66, 4),
        ],
        &[
            cap("SHIFT", SHIFT, 7),
            cap("Z", 0x03, 4),
            cap("X", 0x13, 4),
            cap("C", 0x23, 4),
            cap("V", 0x33, 4),
            cap("B", 0x43, 4),
            cap("N", 0x53, 4),
            cap("M", 0x63, 4),
            cap(",", 0x05, 4),
            cap(".", 0x15, 4),
            cap("/", 0x25, 4),
            cap("π", 0x35, 4),
            cap("←", 0x55, 4),
            cap("↓", 0x45, 4),
            cap("→", 0x65, 4),
        ],
        &[
            cap("ENG", 0x04, 7),
            cap("GRAPH", GRAPH, 7),
            cap("SPACE", 0x14, 24),
        ],
    ],
    // Modifiers first per ADR-0067 K7, then matrix contacts in row/bit order,
    // then RESET ($70).
    keys: &[
        modifier(SHIFT, "shift", "SHIFT", [0xe1, 0xe5]),
        modifier(CTRL, "ctrl", "CTRL", [0x49, 0]),
        modifier(GRAPH, "graph", "GRAPH", [0x4e, 0]),
        modifier(FUNC, "func", "FUNC", [0x4d, 0]),
        // Row 0
        key(0x00, "digit-1", "1", 0x1e),
        key(0x01, "q", "Q", 0x14),
        key(0x02, "a", "A", 0x04),
        key(0x03, "z", "Z", 0x1d),
        key(0x04, "eng", "ENG DIER'S", 0x2b),
        key(0x05, "comma", ",", 0x36),
        key(0x06, "k", "K", 0x0e),
        key(0x07, "i", "I", 0x0c),
        key(0x08, "digit-8", "8", 0x25),
        // Row 1
        key(0x10, "digit-2", "2", 0x1f),
        key(0x11, "w", "W", 0x1a),
        key(0x12, "s", "S", 0x16),
        key(0x13, "x", "X", 0x1b),
        key(0x14, "space", "SPACE", 0x2c),
        key(0x15, "period", ".", 0x37),
        key(0x16, "l", "L", 0x0f),
        key(0x17, "o", "O", 0x12),
        key(0x18, "digit-9", "9", 0x26),
        // Row 2
        key(0x20, "digit-3", "3", 0x20),
        key(0x21, "e", "E", 0x08),
        key(0x22, "d", "D", 0x07),
        key(0x23, "c", "C", 0x06),
        key(0x24, "home-clr", "HOME / CLR", 0x4a),
        key(0x25, "slash", "/", 0x38),
        key(0x26, "semicolon", ";", 0x33),
        key(0x27, "p", "P", 0x13),
        key(0x28, "digit-0", "0", 0x27),
        // Row 3
        key(0x30, "digit-4", "4", 0x21),
        key(0x31, "r", "R", 0x15),
        key(0x32, "f", "F", 0x09),
        key(0x33, "v", "V", 0x19),
        key(0x34, "ins-del", "INS / DEL", 0x2a),
        key(0x35, "pi", "π", 0x55),
        key(0x36, "colon", ":", 0x34),
        key(0x37, "at", "@", 0x35),
        key(0x38, "minus", "-", 0x2d),
        // Row 4
        key(0x40, "digit-5", "5", 0x22),
        key(0x41, "t", "T", 0x17),
        key(0x42, "g", "G", 0x0a),
        key(0x43, "b", "B", 0x05),
        key(0x45, "down", "↓", 0x51),
        key(0x46, "right-bracket", "]", 0x30),
        key(0x47, "left-bracket", "[", 0x2f),
        key(0x48, "caret", "^", 0x2e),
        // Row 5
        key(0x50, "digit-6", "6", 0x23),
        key(0x51, "y", "Y", 0x1c),
        key(0x52, "h", "H", 0x0b),
        key(0x53, "n", "N", 0x11),
        key(0x55, "left", "←", 0x50),
        key(0x56, "return", "CR", 0x28),
        key(0x58, "yen", "¥", 0x31),
        // Row 6
        key(0x60, "digit-7", "7", 0x24),
        key(0x61, "u", "U", 0x18),
        key(0x62, "j", "J", 0x0d),
        key(0x63, "m", "M", 0x10),
        key(0x65, "right", "→", 0x4f),
        key(0x66, "up", "↑", 0x52),
        key(0x68, "break", "BREAK", 0x4b),
        // Separate RESET (NMI) switch
        key(SC_RESET, "reset", "RESET", 0x4c),
    ],
    // Standard SC-3000 JIS-derived character table (ADR-0067 §4.4, §10).
    // Letters produce ASCII capitals unshifted on SC-3000 BASIC (SHIFT+letter
    // selects graphics/keywords), so both cases map to the unshifted letter key.
    characters: &[
        plain('1', 0x00),
        shifted('!', 0x00),
        plain('2', 0x10),
        shifted('"', 0x10),
        plain('3', 0x20),
        shifted('#', 0x20),
        plain('4', 0x30),
        shifted('$', 0x30),
        plain('5', 0x40),
        shifted('%', 0x40),
        plain('6', 0x50),
        shifted('&', 0x50),
        plain('7', 0x60),
        shifted('\'', 0x60),
        plain('8', 0x08),
        shifted('(', 0x08),
        plain('9', 0x18),
        shifted(')', 0x18),
        plain('0', 0x28),
        plain('-', 0x38),
        shifted('=', 0x38),
        plain('^', 0x48),
        shifted('~', 0x48),
        plain('\\', 0x58),
        plain('¥', 0x58),
        shifted('|', 0x58),
        plain('@', 0x37),
        shifted('`', 0x37),
        plain('[', 0x47),
        shifted('{', 0x47),
        plain(';', 0x26),
        shifted('+', 0x26),
        plain(':', 0x36),
        shifted('*', 0x36),
        plain(']', 0x46),
        shifted('}', 0x46),
        plain(',', 0x05),
        shifted('<', 0x05),
        plain('.', 0x15),
        shifted('>', 0x15),
        plain('/', 0x25),
        shifted('?', 0x25),
        plain('π', 0x35),
        plain(' ', 0x14),
        plain('a', 0x02),
        plain('A', 0x02),
        plain('b', 0x43),
        plain('B', 0x43),
        plain('c', 0x23),
        plain('C', 0x23),
        plain('d', 0x22),
        plain('D', 0x22),
        plain('e', 0x21),
        plain('E', 0x21),
        plain('f', 0x32),
        plain('F', 0x32),
        plain('g', 0x42),
        plain('G', 0x42),
        plain('h', 0x52),
        plain('H', 0x52),
        plain('i', 0x07),
        plain('I', 0x07),
        plain('j', 0x62),
        plain('J', 0x62),
        plain('k', 0x06),
        plain('K', 0x06),
        plain('l', 0x16),
        plain('L', 0x16),
        plain('m', 0x63),
        plain('M', 0x63),
        plain('n', 0x53),
        plain('N', 0x53),
        plain('o', 0x17),
        plain('O', 0x17),
        plain('p', 0x27),
        plain('P', 0x27),
        plain('q', 0x01),
        plain('Q', 0x01),
        plain('r', 0x31),
        plain('R', 0x31),
        plain('s', 0x12),
        plain('S', 0x12),
        plain('t', 0x41),
        plain('T', 0x41),
        plain('u', 0x61),
        plain('U', 0x61),
        plain('v', 0x33),
        plain('V', 0x33),
        plain('w', 0x11),
        plain('W', 0x11),
        plain('x', 0x13),
        plain('X', 0x13),
        plain('y', 0x51),
        plain('Y', 0x51),
        plain('z', 0x03),
        plain('Z', 0x03),
    ],
    serial: false,
    tap: 1,
};

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeSet;
    use top_core::sms::ScContact;

    use super::*;

    #[test]
    fn declaration_is_sound_and_covers_every_wired_contact_and_reset() {
        assert_eq!(SC_KEYBOARD.validate(), Ok(()));
        let mut expected = BTreeSet::new();
        for (row, wired) in ScContact::WIRED.into_iter().enumerate() {
            for bit in 0..12 {
                if wired & (1 << bit) != 0 {
                    expected.insert(u8::try_from(row).unwrap() * 16 + bit);
                }
            }
        }
        expected.insert(SC_RESET);
        let declared: BTreeSet<u8> = SC_KEYBOARD.keys.iter().map(|key| key.code).collect();
        assert_eq!(declared, expected);
        assert_eq!(SC_KEYBOARD.keys.len(), 63);
        assert_eq!(SC_KEYBOARD.rows.iter().copied().flatten().count(), 63);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The detachable XEGS keyboard (ADR-0039 §3, ADR-0067).
//!
//! A code is a closed switch. Word zero holds the six-bit POKEY scan
//! positions, word one the KR2 row bits. Both Shift caps share one switch.
//! Ghost contacts belong to the scan, never to the held set. The console
//! buttons keep their own bindings when the keyboard is unplugged.
//!
//! References: `crates/top-machine-a8/src/lib.rs:114` (matrix and KR2),
//! `crates/top-a8/src/keyboard.rs:44` (fitted switches).

use alloc::vec::Vec;
use top_core::a8::{A8SessionExt, GuestLevel, KeyboardModifier, MatrixKey};
use top_host_api::{
    DeviceKeys, KeySet,
    controls::Hint,
    keys::{Cap, KeySize, KeySpec},
};

const SHIFT: u8 = 64 + KeyboardModifier::Shift as u8;
const CONTROL: u8 = 64 + KeyboardModifier::Control as u8;
const BREAK: u8 = 64 + KeyboardModifier::Break as u8;

const fn cap(mark: &'static str, code: u8, width: u8) -> Cap {
    Cap::Key { mark, code, width }
}

const fn key(code: u8, key: &'static str, label: &'static str, usage: [u16; 2]) -> KeySpec {
    KeySpec {
        code,
        key,
        label,
        usage,
        hint: Hint::None,
        quick: false,
        modifier: matches!(code, SHIFT | CONTROL),
    }
}

/// Host positions follow the ANSI layout. The arrow legends share their
/// contacts with punctuation and add Control while typing.
pub const KEYBOARD: DeviceKeys = DeviceKeys {
    key: "a8-keyboard",
    size: KeySize::Wide,
    rows: &[
        &[
            cap("Esc", 0x1c, 5),
            cap("1", 0x1f, 4),
            cap("2", 0x1e, 4),
            cap("3", 0x1a, 4),
            cap("4", 0x18, 4),
            cap("5", 0x1d, 4),
            cap("6", 0x1b, 4),
            cap("7", 0x33, 4),
            cap("8", 0x35, 4),
            cap("9", 0x30, 4),
            cap("0", 0x32, 4),
            cap("<", 0x36, 4),
            cap(">", 0x37, 4),
            cap("Back Sp", 0x34, 7),
        ],
        &[
            cap("Tab", 0x2c, 7),
            cap("Q", 0x2f, 4),
            cap("W", 0x2e, 4),
            cap("E", 0x2a, 4),
            cap("R", 0x28, 4),
            cap("T", 0x2d, 4),
            cap("Y", 0x2b, 4),
            cap("U", 0x0b, 4),
            cap("I", 0x0d, 4),
            cap("O", 0x08, 4),
            cap("P", 0x0a, 4),
            cap("- ↑", 0x0e, 4),
            cap("= ↓", 0x0f, 4),
            cap("Return", 0x0c, 5),
        ],
        &[
            cap("Control", CONTROL, 8),
            cap("A", 0x3f, 4),
            cap("S", 0x3e, 4),
            cap("D", 0x3a, 4),
            cap("F", 0x38, 4),
            cap("G", 0x3d, 4),
            cap("H", 0x39, 4),
            cap("J", 0x01, 4),
            cap("K", 0x05, 4),
            cap("L", 0x00, 4),
            cap(";", 0x02, 4),
            cap("+ ←", 0x06, 4),
            cap("* →", 0x07, 4),
            cap("Caps", 0x3c, 4),
        ],
        &[
            cap("Shift", SHIFT, 10),
            cap("Z", 0x17, 4),
            cap("X", 0x16, 4),
            cap("C", 0x12, 4),
            cap("V", 0x10, 4),
            cap("B", 0x15, 4),
            cap("N", 0x23, 4),
            cap("M", 0x25, 4),
            cap(",", 0x20, 4),
            cap(".", 0x22, 4),
            cap("/", 0x26, 4),
            cap("Inverse", 0x27, 6),
            cap("Shift", SHIFT, 4),
        ],
        &[
            cap("Help", 0x11, 8),
            cap("Space", 0x21, 46),
            cap("Break", BREAK, 8),
        ],
    ],
    keys: &[
        key(SHIFT, "shift", "Shift", [0xe1, 0xe5]),
        key(CONTROL, "control", "Control", [0xe0, 0xe4]),
        key(0x1c, "escape", "Escape", [0x29, 0]),
        key(0x1f, "digit-1", "1", [0x1e, 0]),
        key(0x1e, "digit-2", "2", [0x1f, 0]),
        key(0x1a, "digit-3", "3", [0x20, 0]),
        key(0x18, "digit-4", "4", [0x21, 0]),
        key(0x1d, "digit-5", "5", [0x22, 0]),
        key(0x1b, "digit-6", "6", [0x23, 0]),
        key(0x33, "digit-7", "7", [0x24, 0]),
        key(0x35, "digit-8", "8", [0x25, 0]),
        key(0x30, "digit-9", "9", [0x26, 0]),
        key(0x32, "digit-0", "0", [0x27, 0]),
        key(0x36, "less-than", "<", [0x2f, 0]),
        key(0x37, "greater-than", ">", [0x30, 0]),
        key(0x34, "backspace", "Backspace", [0x2a, 0]),
        key(0x2c, "tab", "Tab", [0x2b, 0]),
        key(0x2f, "q", "Q", [0x14, 0]),
        key(0x2e, "w", "W", [0x1a, 0]),
        key(0x2a, "e", "E", [0x08, 0]),
        key(0x28, "r", "R", [0x15, 0]),
        key(0x2d, "t", "T", [0x17, 0]),
        key(0x2b, "y", "Y", [0x1c, 0]),
        key(0x0b, "u", "U", [0x18, 0]),
        key(0x0d, "i", "I", [0x0c, 0]),
        key(0x08, "o", "O", [0x12, 0]),
        key(0x0a, "p", "P", [0x13, 0]),
        key(0x0e, "minus", "- ↑", [0x2d, 0x52]),
        key(0x0f, "equals", "= ↓", [0x2e, 0x51]),
        key(0x0c, "return", "Return", [0x28, 0x58]),
        key(0x3f, "a", "A", [0x04, 0]),
        key(0x3e, "s", "S", [0x16, 0]),
        key(0x3a, "d", "D", [0x07, 0]),
        key(0x38, "f", "F", [0x09, 0]),
        key(0x3d, "g", "G", [0x0a, 0]),
        key(0x39, "h", "H", [0x0b, 0]),
        key(0x01, "j", "J", [0x0d, 0]),
        key(0x05, "k", "K", [0x0e, 0]),
        key(0x00, "l", "L", [0x0f, 0]),
        key(0x02, "semicolon", ";", [0x33, 0]),
        key(0x06, "plus", "+ ←", [0x34, 0x50]),
        key(0x07, "asterisk", "* →", [0x31, 0x4f]),
        key(0x3c, "caps", "Caps", [0x39, 0]),
        key(0x17, "z", "Z", [0x1d, 0]),
        key(0x16, "x", "X", [0x1b, 0]),
        key(0x12, "c", "C", [0x06, 0]),
        key(0x10, "v", "V", [0x19, 0]),
        key(0x15, "b", "B", [0x05, 0]),
        key(0x23, "n", "N", [0x11, 0]),
        key(0x25, "m", "M", [0x10, 0]),
        key(0x20, "comma", ",", [0x36, 0]),
        key(0x22, "period", ".", [0x37, 0]),
        key(0x26, "slash", "/", [0x38, 0]),
        key(0x27, "inverse", "Inverse", [0x41, 0]),
        key(0x11, "help", "Help", [0x3f, 0]),
        key(0x21, "space", "Space", [0x2c, 0]),
        key(BREAK, "break", "Break", [0x40, 0x48]),
    ],
    characters: &[],
    serial: false,
    tap: 1,
};

pub(super) fn state(session: &super::A8Session) -> KeySet {
    let (matrix, extra) = session.system.a8_keyboard_contacts();
    KeySet([matrix, u64::from(extra), 0, 0])
}

/// Release in reverse order, then press in declaration order. A modifier
/// leads its key and outlasts it, including when a whole chord changes.
pub(super) fn levels(before: KeySet, down: KeySet, levels: &mut Vec<GuestLevel>) {
    let mut change = |code, pressed| {
        let level = match code {
            SHIFT => GuestLevel::Modifier(KeyboardModifier::Shift, pressed),
            CONTROL => GuestLevel::Modifier(KeyboardModifier::Control, pressed),
            BREAK => GuestLevel::Modifier(KeyboardModifier::Break, pressed),
            _ => GuestLevel::Key(
                MatrixKey::from_scan_code(code).expect("fitted key"),
                pressed,
            ),
        };
        levels.push(level);
    };
    for key in KEYBOARD.keys.iter().rev() {
        if before.contains(key.code) && !down.contains(key.code) {
            change(key.code, false);
        }
    }
    for key in KEYBOARD.keys {
        if down.contains(key.code) && !before.contains(key.code) {
            change(key.code, true);
        }
    }
}

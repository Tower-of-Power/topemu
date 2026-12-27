// SPDX-License-Identifier: MPL-2.0
//! The keyboard of the Odyssey² and Videopac as data (ADR-0067 §10).
//!
//! Answered from [`PortSet::keys`](top_host_api::PortSet::keys) on
//! [`DevicePath::CONSOLE`](top_host_api::DevicePath::CONSOLE) and driven by
//! [`HostEventKind::Keys`](top_host_api::HostEventKind::Keys). Legacy
//! recordings that carry [`HostEventKind::ScKeyboard`](top_host_api::HostEventKind::ScKeyboard)
//! remain accepted in [`super::input`].
//!
//! ## Videopac+ contacts
//!
//! 1. P2 selects two more rows, 6 (all columns) and 7 (0–2 and 7).
//!    Each contact is a level, including those hidden by a higher column.
//!    This is single-source (MAME), pending U-4198. \[1\]
//! 2. Host codes and bindings for the original six rows and RESET stay
//!    fixed. RETURN occupies matrix position 48, already RESET in movies,
//!    so RETURN gets host code 64. The other added codes equal their
//!    matrix positions. Host Escape leaves typing mode (ADR-0067 §10).
//!
//! ## References
//!
//! 1. MAME at `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/mame/philips/odyssey2.cpp:707-722`. See `top-odyssey2`, plus note 6.

use top_core::odyssey2::{Key, PlusKey};
use top_host_api::{
    DeviceKeys,
    controls::Hint,
    keys::{Cap, KeySize, KeySpec},
};

/// The code of RESET, after the 48 places of the base matrix.
pub(super) const ODYSSEY2_RESET: u8 = 48;

/// The keys as printed on the console. A code is `row × 8 + column` of the
/// matrix, as [`Key::code`] has it. Y and YES are one contact, and so are N
/// and NO. The digits choose a game at the SELECT GAME prompt.
pub const KEYBOARD: DeviceKeys = DeviceKeys {
    key: "odyssey2-keyboard",
    size: KeySize::Wide,
    rows: &[
        &[
            cap("1", Key::Digit1.code()),
            cap("2", Key::Digit2.code()),
            cap("3", Key::Digit3.code()),
            cap("4", Key::Digit4.code()),
            cap("5", Key::Digit5.code()),
            cap("6", Key::Digit6.code()),
            cap("7", Key::Digit7.code()),
            cap("8", Key::Digit8.code()),
            cap("9", Key::Digit9.code()),
            cap("0", Key::Digit0.code()),
        ],
        &[
            cap("+", Key::Plus.code()),
            cap("-", Key::Minus.code()),
            cap("×", Key::Multiply.code()),
            cap("÷", Key::Divide.code()),
            cap("=", Key::Equals.code()),
            cap("YES", Key::Yes.code()),
            cap("NO", Key::No.code()),
            cap("CLEAR", Key::Clear.code()),
            cap("ENTER", Key::Enter.code()),
            cap("RESET", ODYSSEY2_RESET),
        ],
        &[
            cap("Q", Key::Q.code()),
            cap("W", Key::W.code()),
            cap("E", Key::E.code()),
            cap("R", Key::R.code()),
            cap("T", Key::T.code()),
            cap("Y", Key::Yes.code()),
            cap("U", Key::U.code()),
            cap("I", Key::I.code()),
            cap("O", Key::O.code()),
            cap("P", Key::P.code()),
        ],
        &[
            cap("A", Key::A.code()),
            cap("S", Key::S.code()),
            cap("D", Key::D.code()),
            cap("F", Key::F.code()),
            cap("G", Key::G.code()),
            cap("H", Key::H.code()),
            cap("J", Key::J.code()),
            cap("K", Key::K.code()),
            cap("L", Key::L.code()),
            cap("?", Key::Question.code()),
        ],
        &[
            cap("Z", Key::Z.code()),
            cap("X", Key::X.code()),
            cap("C", Key::C.code()),
            cap("V", Key::V.code()),
            cap("B", Key::B.code()),
            cap("N", Key::No.code()),
            cap("M", Key::M.code()),
            cap(".", Key::Period.code()),
            cap("SPACE", Key::Space.code()),
        ],
    ],
    keys: &[
        digit(Key::Digit0, "digit-0", "0", 0x27),
        digit(Key::Digit1, "digit-1", "1", 0x1e),
        digit(Key::Digit2, "digit-2", "2", 0x1f),
        digit(Key::Digit3, "digit-3", "3", 0x20),
        digit(Key::Digit4, "digit-4", "4", 0x21),
        digit(Key::Digit5, "digit-5", "5", 0x22),
        digit(Key::Digit6, "digit-6", "6", 0x23),
        digit(Key::Digit7, "digit-7", "7", 0x24),
        digit(Key::Digit8, "digit-8", "8", 0x25),
        digit(Key::Digit9, "digit-9", "9", 0x26),
        key(Key::Space, "space", "SPACE", 0x2c),
        key(Key::Question, "question", "?", 0x38),
        key(Key::L, "l", "L", 0x0f),
        key(Key::P, "p", "P", 0x13),
        key(Key::Plus, "plus", "+", 0x57),
        key(Key::W, "w", "W", 0x1a),
        key(Key::E, "e", "E", 0x08),
        key(Key::R, "r", "R", 0x15),
        key(Key::T, "t", "T", 0x17),
        key(Key::U, "u", "U", 0x18),
        key(Key::I, "i", "I", 0x0c),
        key(Key::O, "o", "O", 0x12),
        key(Key::Q, "q", "Q", 0x14),
        key(Key::S, "s", "S", 0x16),
        key(Key::D, "d", "D", 0x07),
        key(Key::F, "f", "F", 0x09),
        key(Key::G, "g", "G", 0x0a),
        key(Key::H, "h", "H", 0x0b),
        key(Key::J, "j", "J", 0x0d),
        key(Key::K, "k", "K", 0x0e),
        key(Key::A, "a", "A", 0x04),
        key(Key::Z, "z", "Z", 0x1d),
        key(Key::X, "x", "X", 0x1b),
        key(Key::C, "c", "C", 0x06),
        key(Key::V, "v", "V", 0x19),
        key(Key::B, "b", "B", 0x05),
        key(Key::M, "m", "M", 0x10),
        key(Key::Period, "period", ".", 0x37),
        key(Key::Minus, "minus", "-", 0x2d),
        key(Key::Multiply, "multiply", "×", 0x55),
        key(Key::Divide, "divide", "÷", 0x54),
        key(Key::Equals, "equals", "=", 0x2e),
        key(Key::Yes, "y-yes", "Y / YES", 0x1c),
        key(Key::No, "n-no", "N / NO", 0x11),
        key(Key::Clear, "clear", "CLEAR", 0x2a),
        key(Key::Enter, "enter", "ENTER", 0x28),
        KeySpec {
            code: ODYSSEY2_RESET,
            key: "reset",
            label: "RESET",
            usage: [0x4c, 0],
            hint: Hint::None,
            quick: false,
            modifier: false,
        },
    ],
    characters: &[],
    serial: false,
    tap: 1,
};

const fn cap(mark: &'static str, code: u8) -> Cap {
    Cap::Key {
        mark,
        code,
        width: 4,
    }
}

const fn key(key: Key, name: &'static str, label: &'static str, usage: u16) -> KeySpec {
    KeySpec {
        code: key.code(),
        key: name,
        label,
        usage: [usage, 0],
        hint: Hint::None,
        quick: false,
        modifier: false,
    }
}

const fn digit(place: Key, name: &'static str, label: &'static str, usage: u16) -> KeySpec {
    KeySpec {
        hint: Hint::StartKey,
        quick: true,
        ..key(place, name, label, usage)
    }
}

/// The two extra panel rows, with modifiers first (ADR-0067).
pub(super) const PLUS_KEYS: [(PlusKey, KeySpec); 12] = [
    extra(PlusKey::Shift, "shift", "SHIFT", 0xe1),
    extra(PlusKey::Control, "control", "CTRL", 0xe0),
    extra(PlusKey::Lock, "lock", "LOCK", 0x39),
    extra(PlusKey::Break, "break", "BREAK", 0x48),
    extra(PlusKey::Escape, "escape", "ESC", 0),
    extra(PlusKey::Return, "return", "RETURN", 0x58),
    extra(PlusKey::Colon, "colon", ":", 0x33),
    extra(PlusKey::Bar, "bar", "|", 0x31),
    extra(PlusKey::Bracket, "bracket", "]", 0x30),
    extra(PlusKey::Diaeresis, "diaeresis", "¨", 0x34),
    extra(PlusKey::Comma, "comma", ",", 0x36),
    extra(PlusKey::Less, "less", "<", 0x64),
];

const fn extra(
    contact: PlusKey,
    name: &'static str,
    label: &'static str,
    usage: u16,
) -> (PlusKey, KeySpec) {
    let code = match contact {
        PlusKey::Return => 64,
        _ => contact as u8,
    };
    let spec = KeySpec {
        code,
        key: name,
        label,
        usage: [usage, 0],
        hint: Hint::None,
        quick: false,
        modifier: matches!(contact, PlusKey::Shift | PlusKey::Control),
    };
    (contact, spec)
}

const fn extra_row(start: usize) -> [Cap; 6] {
    let mut row = [Cap::Gap { width: 4 }; 6];
    let mut i = 0;
    while i < row.len() {
        let spec = PLUS_KEYS[start + i].1;
        row[i] = cap(spec.label, spec.code);
        i += 1;
    }
    row
}

const fn plus_keys() -> [KeySpec; PLUS_KEYS.len() + KEYBOARD.keys.len()] {
    let mut keys = [PLUS_KEYS[0].1; PLUS_KEYS.len() + KEYBOARD.keys.len()];
    let mut i = 0;
    while i < keys.len() {
        keys[i] = if i < PLUS_KEYS.len() {
            PLUS_KEYS[i].1
        } else {
            KEYBOARD.keys[i - PLUS_KEYS.len()]
        };
        i += 1;
    }
    keys
}

/// The G7400 and Jopac expose the same base contacts and twelve more.
pub const PLUS_KEYBOARD: DeviceKeys = DeviceKeys {
    rows: &[
        KEYBOARD.rows[0],
        KEYBOARD.rows[1],
        KEYBOARD.rows[2],
        KEYBOARD.rows[3],
        KEYBOARD.rows[4],
        &extra_row(0),
        &extra_row(6),
    ],
    keys: &plus_keys(),
    ..KEYBOARD
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cap_carries_the_name_of_its_key() {
        for cap in KEYBOARD.rows.iter().copied().flatten() {
            let Cap::Key { mark, code, .. } = *cap else {
                continue;
            };
            let key = KEYBOARD.keys.iter().find(|key| key.code == code);
            let label = key.unwrap().label;
            assert!(label.split(" / ").any(|name| name == mark), "{mark}");
        }
    }

    #[test]
    fn the_declaration_is_sound() {
        assert_eq!(KEYBOARD.validate(), Ok(()));
        // 49 marks on the 46 contacts of the matrix and RESET.
        assert_eq!(KEYBOARD.keys.len(), 47);
        assert_eq!(KEYBOARD.rows.iter().copied().flatten().count(), 49);
    }
}

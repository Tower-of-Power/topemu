// SPDX-License-Identifier: MPL-2.0
//! The keyboard of the Odyssey² and Videopac as data (ADR-0067 §10).
//!
//! Answered from [`PortSet::keys`](top_host_api::PortSet::keys) on
//! [`DevicePath::CONSOLE`](top_host_api::DevicePath::CONSOLE) and driven by
//! [`HostEventKind::Keys`](top_host_api::HostEventKind::Keys). Legacy
//! recordings that carry [`HostEventKind::ScKeyboard`](top_host_api::HostEventKind::ScKeyboard)
//! remain accepted in [`super::input`].

use top_core::odyssey2::Key;
use top_host_api::{
    DeviceKeys,
    controls::Hint,
    keys::{Cap, KeySize, KeySpec},
};

/// The code of RESET, after the 48 places of the matrix.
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

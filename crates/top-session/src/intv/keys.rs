// SPDX-License-Identifier: MPL-2.0
//! The twelve keys of a hand controller as data (ADR-0067 §10).
//!
//! A code is the machine's own [`Key`] number, so the held set is the `keys`
//! word of the contacts. The keypad is a matrix of levels; the machine makes the
//! OR with the disc and the action buttons.
//!
//! [`HostEventKind::Keys`] and the older `AtariKeypad` set the same word, and
//! the last event wins.
//!
//! [`HostEventKind::Keys`]: top_host_api::HostEventKind::Keys

use top_core::intv::Key;
use top_host_api::{
    controls::Hint,
    keys::{Cap, DeviceKeys, KeySet, KeySize, KeySpec},
};

const fn cap(mark: &'static str, key: Key) -> Cap {
    Cap::Key {
        mark,
        code: key as u8,
        width: 4,
    }
}

const fn key(code: Key, key: &'static str, label: &'static str, usage: [u16; 2]) -> KeySpec {
    KeySpec {
        code: code as u8,
        key,
        label,
        usage,
        // Programs can ask for a keypad press or the disc. The disc stays
        // on the two axes of HAND, separate from the keypad contacts.
        hint: Hint::StartKey,
        quick: true,
        modifier: false,
    }
}

/// Every key is a quick key: a game asks for all of them in play. A tap lasts
/// two fields, a guess: how often the Executive reads the keypad is not
/// measured.
pub const KEYS: DeviceKeys = DeviceKeys {
    key: "intv-hand",
    size: KeySize::Pad,
    rows: &[
        &[cap("1", Key::One), cap("2", Key::Two), cap("3", Key::Three)],
        &[cap("4", Key::Four), cap("5", Key::Five), cap("6", Key::Six)],
        &[
            cap("7", Key::Seven),
            cap("8", Key::Eight),
            cap("9", Key::Nine),
        ],
        &[
            cap("Clear", Key::Clear),
            cap("0", Key::Zero),
            cap("Enter", Key::Enter),
        ],
    ],
    keys: &[
        key(Key::One, "digit-1", "1", [0x1e, 0x59]),
        key(Key::Two, "digit-2", "2", [0x1f, 0x5a]),
        key(Key::Three, "digit-3", "3", [0x20, 0x5b]),
        key(Key::Four, "digit-4", "4", [0x21, 0x5c]),
        key(Key::Five, "digit-5", "5", [0x22, 0x5d]),
        key(Key::Six, "digit-6", "6", [0x23, 0x5e]),
        key(Key::Seven, "digit-7", "7", [0x24, 0x5f]),
        key(Key::Eight, "digit-8", "8", [0x25, 0x60]),
        key(Key::Nine, "digit-9", "9", [0x26, 0x61]),
        // `[` and the numeric `*`.
        key(Key::Clear, "clear", "Clear", [0x2f, 0x55]),
        key(Key::Zero, "digit-0", "0", [0x27, 0x62]),
        // `]` and the numeric Enter.
        key(Key::Enter, "enter", "Enter", [0x30, 0x58]),
    ],
    characters: &[],
    serial: false,
    tap: 2,
};

/// The `keys` word of the contacts as a set. A bit of the word is a code.
pub(super) fn held_set(keys: u16) -> KeySet {
    KeySet([keys.into(), 0, 0, 0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declaration_is_sound_and_has_every_key() {
        assert_eq!(KEYS.validate(), Ok(()));
        assert_eq!(KEYS.key, crate::intv::HAND.key);
        assert_eq!(KEYS.check(&held_set(0x0fff)), Ok(()));
        assert!(KEYS.check(&held_set(0x1000)).is_err());
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The keypad of an Atari 5200 controller as data (ADR-0067 §10).
//!
//! The on-screen keypad is drawn from this table. The session does not answer
//! it from [`PortSet::keys`](top_host_api::PortSet::keys) yet: its keys still
//! travel in [`HostEventKind::Atari5200`](top_host_api::HostEventKind), until
//! the family moves (step 13 of the ADR).

use top_host_api::{
    DeviceKeys,
    a5200::Key,
    controls::Hint,
    keys::{Cap, KeySize, KeySpec},
};

/// The fifteen keys of a CX52, by [`Key`].
pub const A5200_KEYPAD: DeviceKeys = DeviceKeys {
    key: "a5200-keypad",
    size: KeySize::Pad,
    rows: &[
        &[
            cap("Start", Key::Start),
            cap("Pause", Key::Pause),
            cap("Reset", Key::Reset),
        ],
        &[cap("1", Key::One), cap("2", Key::Two), cap("3", Key::Three)],
        &[cap("4", Key::Four), cap("5", Key::Five), cap("6", Key::Six)],
        &[
            cap("7", Key::Seven),
            cap("8", Key::Eight),
            cap("9", Key::Nine),
        ],
        &[
            cap("*", Key::Star),
            cap("0", Key::Zero),
            cap("#", Key::Hash),
        ],
    ],
    keys: &[
        key(Key::One, "digit-1", "1", [0x1e, 0x59]),
        key(Key::Two, "digit-2", "2", [0x1f, 0x5a]),
        key(Key::Three, "digit-3", "3", [0x20, 0x5b]),
        KeySpec {
            hint: Hint::Pad(3),
            ..key(Key::Start, "start", "Start", [0; 2])
        },
        key(Key::Four, "digit-4", "4", [0x21, 0x5c]),
        key(Key::Five, "digit-5", "5", [0x22, 0x5d]),
        key(Key::Six, "digit-6", "6", [0x23, 0x5e]),
        KeySpec {
            hint: Hint::Pad(2),
            ..key(Key::Pause, "pause", "Pause", [0; 2])
        },
        key(Key::Seven, "digit-7", "7", [0x24, 0x5f]),
        key(Key::Eight, "digit-8", "8", [0x25, 0x60]),
        key(Key::Nine, "digit-9", "9", [0x26, 0x61]),
        key(Key::Reset, "reset", "Reset", [0; 2]),
        key(Key::Star, "star", "*", [0x2f, 0x55]),
        key(Key::Zero, "digit-0", "0", [0x27, 0x62]),
        key(Key::Hash, "hash", "#", [0x30, 0x63]),
    ],
    characters: &[],
    serial: false,
    tap: 4,
};

const fn cap(mark: &'static str, key: Key) -> Cap {
    Cap::Key {
        mark,
        code: key as u8,
        width: 4,
    }
}

const fn key(key: Key, name: &'static str, label: &'static str, usage: [u16; 2]) -> KeySpec {
    KeySpec {
        code: key as u8,
        key: name,
        label,
        usage,
        hint: Hint::None,
        quick: true,
        modifier: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cap_carries_the_name_of_its_key() {
        for cap in A5200_KEYPAD.rows.iter().copied().flatten() {
            let Cap::Key { mark, code, .. } = *cap else {
                continue;
            };
            let key = A5200_KEYPAD.keys.iter().find(|key| key.code == code);
            let label = key.unwrap().label;
            assert!(label.split(" / ").any(|name| name == mark), "{mark}");
        }
    }

    #[test]
    fn the_declaration_is_sound() {
        assert_eq!(A5200_KEYPAD.validate(), Ok(()));
        assert_eq!(A5200_KEYPAD.keys.len(), 15);
    }
}

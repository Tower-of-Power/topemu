// SPDX-License-Identifier: MPL-2.0
//! The keypad of a Jaguar controller as data (ADR-0067 §10).
//!
//! Answered from [`PortSet::keys`](top_host_api::PortSet::keys) on direct
//! keypad controllers (pad and rotaries) and connected Team Tap sockets, and
//! driven by [`HostEventKind::Keys`](top_host_api::HostEventKind::Keys).
//! Legacy [`HostEventKind::AtariKeypad`](top_host_api::HostEventKind::AtariKeypad)
//! and [`HostEventKind::JagTapKeypad`](top_host_api::HostEventKind::JagTapKeypad)
//! events remain accepted in [`super`] so existing movies replay identically.

use top_host_api::{
    DeviceKeys,
    controls::Hint,
    keys::{Cap, KeySize, KeySpec},
};

/// The twelve number keys. A code counts across and down, from 0 for `1` to
/// 11 for `#`.
pub const KEYPAD: DeviceKeys = DeviceKeys {
    key: "jag-keypad",
    size: KeySize::Pad,
    rows: &[
        &[cap("1", 0), cap("2", 1), cap("3", 2)],
        &[cap("4", 3), cap("5", 4), cap("6", 5)],
        &[cap("7", 6), cap("8", 7), cap("9", 8)],
        &[cap("*", 9), cap("0", 10), cap("#", 11)],
    ],
    keys: &[
        key(0, "digit-1", "1", [0x1e, 0x59]),
        key(1, "digit-2", "2", [0x1f, 0x5a]),
        key(2, "digit-3", "3", [0x20, 0x5b]),
        KeySpec {
            hint: Hint::Pad(10),
            ..key(3, "digit-4", "4", [0x21, 0x5c])
        },
        key(4, "digit-5", "5", [0x22, 0x5d]),
        KeySpec {
            hint: Hint::Pad(11),
            ..key(5, "digit-6", "6", [0x23, 0x5e])
        },
        key(6, "digit-7", "7", [0x24, 0x5f]),
        key(7, "digit-8", "8", [0x25, 0x60]),
        KeySpec {
            hint: Hint::Pad(9),
            ..key(8, "digit-9", "9", [0x26, 0x61])
        },
        key(9, "star", "*", [0x2f, 0x55]),
        key(10, "digit-0", "0", [0x27, 0x62]),
        key(11, "hash", "#", [0x30, 0x58]),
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

const fn key(code: u8, name: &'static str, label: &'static str, usage: [u16; 2]) -> KeySpec {
    KeySpec {
        code,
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
        for cap in KEYPAD.rows.iter().copied().flatten() {
            let Cap::Key { mark, code, .. } = *cap else {
                continue;
            };
            let key = KEYPAD.keys.iter().find(|key| key.code == code);
            let label = key.unwrap().label;
            assert!(label.split(" / ").any(|name| name == mark), "{mark}");
        }
    }

    #[test]
    fn the_declaration_is_sound() {
        assert_eq!(KEYPAD.validate(), Ok(()));
        assert_eq!(KEYPAD.keys.len(), 12);
    }
}

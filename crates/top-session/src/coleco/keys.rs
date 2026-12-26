// SPDX-License-Identifier: MPL-2.0
//! The twelve keys of the controllers, as data (ADR-0067 §1 and §10).
//!
//! The Hand Controller, the Super Action Controller and the Roller Controller
//! have the same pad. A code is the key's place in `top_coleco`'s `Key`, so
//! the codes of the lines stay in the machine. Expansion Module #2 has no keys.
//! The purple and blue buttons use the keypad's lines and are controls.

use top_host_api::{
    controls::Hint,
    keys::{Cap, DeviceKeys, KeySize, KeySpec},
};

use super::devices::{HAND, ROLLER, SUPER_ACTION};

const STAR: u8 = 10;
const HASH: u8 = 11;

const fn cap(mark: &'static str, code: u8) -> Cap {
    Cap::Key {
        mark,
        code,
        width: 4,
    }
}

/// `usage` is the default host key of the first and of the second keypad.
const fn key(code: u8, key: &'static str, label: &'static str, usage: [u16; 2]) -> KeySpec {
    KeySpec {
        code,
        key,
        label,
        usage,
        // The usual skill menu takes 1 to 8 (ADR-0067, Context).
        hint: match code {
            1..=8 => Hint::StartKey,
            _ => Hint::None,
        },
        quick: true,
        modifier: false,
    }
}

const ROWS: &[&[Cap]] = &[
    &[cap("1", 1), cap("2", 2), cap("3", 3)],
    &[cap("4", 4), cap("5", 5), cap("6", 6)],
    &[cap("7", 7), cap("8", 8), cap("9", 9)],
    &[cap("*", STAR), cap("0", 0), cap("#", HASH)],
];

/// The number row with `[` and `]`, and the numeric keypad with `*` and `Enter`,
/// by USB keyboard usage.
const KEYS: &[KeySpec] = &[
    key(0, "digit-0", "0", [0x27, 0x62]),
    key(1, "digit-1", "1", [0x1e, 0x59]),
    key(2, "digit-2", "2", [0x1f, 0x5a]),
    key(3, "digit-3", "3", [0x20, 0x5b]),
    key(4, "digit-4", "4", [0x21, 0x5c]),
    key(5, "digit-5", "5", [0x22, 0x5d]),
    key(6, "digit-6", "6", [0x23, 0x5e]),
    key(7, "digit-7", "7", [0x24, 0x5f]),
    key(8, "digit-8", "8", [0x25, 0x60]),
    key(9, "digit-9", "9", [0x26, 0x61]),
    key(STAR, "star", "*", [0x2f, 0x55]),
    key(HASH, "hash", "#", [0x30, 0x58]),
];

/// The three units share the table; the settings of each are its own.
const fn pad(key: &'static str) -> DeviceKeys {
    DeviceKeys {
        key,
        size: KeySize::Pad,
        rows: ROWS,
        keys: KEYS,
        characters: &[],
        serial: false,
        // The firmware's scan rate is not measured: two fields are a guess.
        tap: 2,
    }
}

pub static HAND_KEYS: DeviceKeys = pad(HAND.key);
pub static SUPER_ACTION_KEYS: DeviceKeys = pad(SUPER_ACTION.key);
pub static ROLLER_KEYS: DeviceKeys = pad(ROLLER.key);

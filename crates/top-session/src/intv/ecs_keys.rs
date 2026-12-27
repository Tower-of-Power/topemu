// SPDX-License-Identifier: MPL-2.0
//! ECS keyboards as level devices (ADR-0067 §10). The codes are physical
//! contacts, as specified in `top_intv::ecs::keyboard`, references 4 and 5.
//! Each fits in the first word of a `KeySet`. A tap lasts at least two
//! fields, the same host policy as the hand controller.

use top_host_api::{
    controls::Hint,
    keys::{Cap, DeviceKeys, KeySize, KeySpec},
};

// Each panel position supplies both its cap and its binding. The first
// two computer keys are the modifiers, in declaration order.
macro_rules! keyboard {
    ($name:literal, $([$($code:literal $key:literal $mark:literal $usage:literal),+]),+ $(,)?) => {
        DeviceKeys {
            key: $name,
            size: KeySize::Wide,
            rows: &[$(&[$(Cap::Key { mark: $mark, code: $code, width: 4 }),+]),+],
            keys: &[$($(KeySpec {
                code: $code,
                key: $key,
                label: $mark,
                usage: [$usage, 0],
                hint: Hint::None,
                quick: false,
                modifier: matches!($usage, 0xe0 | 0xe1),
            }),+),+],
            characters: &[],
            serial: false,
            tap: 2,
        }
    };
}

/// Computer key positions. Shift and Control are ordinary matrix contacts.
pub const COMPUTER_KEYS: DeviceKeys = keyboard!(
    "intv-ecs-computer",
    [
        55 "shift" "Shift" 0xe1, 46 "control" "Ctrl" 0xe0, 4 "escape" "Esc" 0x29,
        44 "digit-1" "1" 0x1e, 37 "digit-2" "2" 0x1f, 36 "digit-3" "3" 0x20,
        29 "digit-4" "4" 0x21, 28 "digit-5" "5" 0x22, 21 "digit-6" "6" 0x23,
        20 "digit-7" "7" 0x24, 13 "digit-8" "8" 0x25, 12 "digit-9" "9" 0x26,
        5 "digit-0" "0" 0x27
    ],
    [
        43 "q" "Q" 0x14, 35 "w" "W" 0x1a, 38 "e" "E" 0x08, 27 "r" "R" 0x15,
        30 "t" "T" 0x17, 19 "y" "Y" 0x1c, 22 "u" "U" 0x18, 11 "i" "I" 0x0c,
        14 "o" "O" 0x12, 3 "p" "P" 0x13, 6 "return" "Return" 0x28
    ],
    [
        47 "a" "A" 0x04, 34 "s" "S" 0x16, 39 "d" "D" 0x07, 26 "f" "F" 0x09,
        31 "g" "G" 0x0a, 18 "h" "H" 0x0b, 23 "j" "J" 0x0d, 10 "k" "K" 0x0e,
        15 "l" "L" 0x0f, 2 "semicolon" ";" 0x33, 42 "up" "↑" 0x52
    ],
    [
        33 "z" "Z" 0x1d, 32 "x" "X" 0x1b, 25 "c" "C" 0x06, 24 "v" "V" 0x19,
        17 "b" "B" 0x05, 16 "n" "N" 0x11, 9 "m" "M" 0x10,
        8 "comma" "," 0x36, 1 "period" "." 0x37, 40 "space" "Space" 0x2c,
        0 "left" "←" 0x50, 41 "down" "↓" 0x51, 45 "right" "→" 0x4f
    ],
);

/// Chromatic rows, one octave per host row, with the highest C on Backspace.
pub const MUSIC_KEYS: DeviceKeys = keyboard!(
    "intv-ecs-music",
    [
        36 "c5" "C5" 0x1e, 37 "cs5" "C#5" 0x1f, 38 "d5" "D5" 0x20,
        39 "ds5" "D#5" 0x21, 40 "e5" "E5" 0x22, 41 "f5" "F5" 0x23,
        42 "fs5" "F#5" 0x24, 43 "g5" "G5" 0x25, 44 "gs5" "G#5" 0x26,
        45 "a5" "A5" 0x27, 46 "as5" "A#5" 0x2d, 47 "b5" "B5" 0x2e,
        48 "c6" "C6" 0x2a
    ],
    [
        24 "c4" "C4" 0x14, 25 "cs4" "C#4" 0x1a, 26 "d4" "D4" 0x08,
        27 "ds4" "D#4" 0x15, 28 "e4" "E4" 0x17, 29 "f4" "F4" 0x1c,
        30 "fs4" "F#4" 0x18, 31 "g4" "G4" 0x0c, 32 "gs4" "G#4" 0x12,
        33 "a4" "A4" 0x13, 34 "as4" "A#4" 0x2f, 35 "b4" "B4" 0x30
    ],
    [
        12 "c3" "C3" 0x04, 13 "cs3" "C#3" 0x16, 14 "d3" "D3" 0x07,
        15 "ds3" "D#3" 0x09, 16 "e3" "E3" 0x0a, 17 "f3" "F3" 0x0b,
        18 "fs3" "F#3" 0x0d, 19 "g3" "G3" 0x0e, 20 "gs3" "G#3" 0x0f,
        21 "a3" "A3" 0x33, 22 "as3" "A#3" 0x34, 23 "b3" "B3" 0x28
    ],
    [
        0 "c2" "C2" 0x1d, 1 "cs2" "C#2" 0x1b, 2 "d2" "D2" 0x06,
        3 "ds2" "D#2" 0x19, 4 "e2" "E2" 0x05, 5 "f2" "F2" 0x11,
        6 "fs2" "F#2" 0x10, 7 "g2" "G2" 0x36, 8 "gs2" "G#2" 0x37,
        9 "a2" "A2" 0x38, 10 "as2" "A#2" 0x2c, 11 "b2" "B2" 0x4f
    ],
);

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::intv::EcsInput;

    #[test]
    fn ecs_declarations_cover_exactly_the_wired_contacts() {
        for (input, keys) in [
            (EcsInput::Computer, COMPUTER_KEYS),
            (EcsInput::Music, MUSIC_KEYS),
        ] {
            assert_eq!(keys.validate(), Ok(()));
            assert_eq!(keys.size, KeySize::Wide);
            assert!(!keys.serial);
            let mut mask = 0_u64;
            for key in keys.keys {
                assert!(!key.quick);
                mask |= 1 << key.code;
            }
            assert_eq!(mask, input.key_mask());
        }
    }
}

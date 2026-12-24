// SPDX-License-Identifier: MPL-2.0
//! AY-3-8914 address order and level registers (lib.rs map and note 5).
//!
//! The registers and generators are the AY core in `top-ay`.

/// AY-3-8910 register number for each address offset from `$01F0`.
pub const REGISTER_ORDER: [u8; 16] = [0, 2, 4, 11, 1, 3, 5, 12, 7, 6, 13, 8, 9, 10, 14, 15];

/// What a level register selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Level {
    /// A fixed level, 0..=15.
    Fixed(u8),
    /// The envelope, shifted right by `shift` steps (0, 1 or 2; U-4303).
    Envelope { shift: u8 },
}

/// Decodes a six-bit level register.
#[must_use]
pub const fn level(register: u8) -> Level {
    match (register >> 4) & 3 {
        0 => Level::Fixed(register & 0x0f),
        3 => Level::Envelope { shift: 0 },
        2 => Level::Envelope { shift: 1 },
        _ => Level::Envelope { shift: 2 },
    }
}

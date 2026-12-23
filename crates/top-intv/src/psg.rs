// SPDX-License-Identifier: MPL-2.0
//! AY-3-8914 address order and level registers (lib.rs map and note 5).
//!
//! The generators themselves are the AY core in `top-ay`; the AY-3-8914
//! variant there is plan ticket C1.

/// AY-3-8910 register number for each address offset from `$01F0`.
pub const REGISTER_ORDER: [u8; 16] = [0, 2, 4, 11, 1, 3, 5, 12, 7, 6, 13, 8, 9, 10, 14, 15];

/// Bits each address offset stores (single source; read-back of the level
/// registers is U-4303).
pub const STORED_BITS: [u8; 16] = [
    0xff, 0xff, 0xff, 0xff, 0x0f, 0x0f, 0x0f, 0xff, 0xff, 0x1f, 0x0f, 0x3f, 0x3f, 0x3f, 0xff, 0xff,
];

/// Address offset of I/O port A, the right hand controller.
pub const PORT_RIGHT: u16 = 0x0e;
/// Address offset of I/O port B, the left hand controller.
pub const PORT_LEFT: u16 = 0x0f;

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

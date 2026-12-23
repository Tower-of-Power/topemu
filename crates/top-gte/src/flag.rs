// SPDX-License-Identifier: MPL-2.0
//! Bits of the FLAG register (control register 31), spec §2.

/// Bit 31: set when any bit of [`ERROR_SOURCES`] is set.
pub const ERROR: u32 = 1 << 31;

/// Bits 30, 29, 28: a MAC1, MAC2 or MAC3 sum exceeded the positive 44-bit range.
pub const MAC_POSITIVE: [u32; 3] = [1 << 30, 1 << 29, 1 << 28];

/// Bits 27, 26, 25: a MAC1, MAC2 or MAC3 sum exceeded the negative 44-bit range.
pub const MAC_NEGATIVE: [u32; 3] = [1 << 27, 1 << 26, 1 << 25];

/// Bits 24, 23, 22: IR1, IR2 or IR3 was saturated.
pub const IR_SATURATED: [u32; 3] = [1 << 24, 1 << 23, 1 << 22];

/// Bits 21, 20, 19: the red, green or blue byte of the colour FIFO was saturated.
pub const COLOUR_SATURATED: [u32; 3] = [1 << 21, 1 << 20, 1 << 19];

/// Bit 18: SZ3 or OTZ was saturated to `0..=0xffff`.
pub const DEPTH_SATURATED: u32 = 1 << 18;

/// Bit 17: the perspective division overflowed and returned `0x1ffff`.
pub const DIVIDE_OVERFLOW: u32 = 1 << 17;

/// Bit 16: a MAC0 result exceeded the positive 32-bit range.
pub const MAC0_POSITIVE: u32 = 1 << 16;

/// Bit 15: a MAC0 result exceeded the negative 32-bit range.
pub const MAC0_NEGATIVE: u32 = 1 << 15;

/// Bits 14, 13: SX2 or SY2 was saturated to `-0x400..=0x3ff`.
pub const SCREEN_SATURATED: [u32; 2] = [1 << 14, 1 << 13];

/// Bit 12: IR0 was saturated to `0..=0x1000`.
pub const IR0_SATURATED: u32 = 1 << 12;

/// Bits a control write can set. Bits 11..0 read zero and bit 31 is derived.
pub const WRITABLE: u32 = 0x7fff_f000;

/// Bits 30..23 and 18..13, whose OR is bit 31.
pub const ERROR_SOURCES: u32 = 0x7f87_e000;

/// Returns `flag` with bit 31 recomputed from the error sources.
#[must_use]
pub const fn with_error(flag: u32) -> u32 {
    if flag & ERROR_SOURCES == 0 {
        flag & !ERROR
    } else {
        flag | ERROR
    }
}

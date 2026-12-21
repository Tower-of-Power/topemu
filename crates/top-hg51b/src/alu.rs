// SPDX-License-Identifier: MPL-2.0
//! 24-bit ALU, barrel shifter, signed 24×24 multiplier, and hardwired operand
//! constants for the Hitachi HG51B169 (`Cx4`) DSP (`cx4.rs` notes 1 and 2).

/// Bit mask for 24-bit datapath values.
pub const MASK_24: u32 = 0x00FF_FFFF;
/// Sign bit (bit 23) of a 24-bit value.
pub const SIGN_24: u32 = 0x0080_0000;

/// Pre-shift amounts selected by opcode subform bits 9:8 for arithmetic and
/// binary logical instructions (`cx4.rs` note 2).
pub const ALU_SHIFTS: [u32; 4] = [0, 1, 8, 16];

/// Read-only hardwired operand constants at register selectors `$50–$5F`
/// (`cx4.rs` note 1). Independent of the 3 KiB internal data ROM.
pub const CONSTANTS: [u32; 16] = [
    0x00_0000, 0xFF_FFFF, 0x00_FF00, 0xFF_0000, 0x00_FFFF, 0xFF_FF00, 0x80_0000, 0x7F_FFFF,
    0x00_8000, 0x00_7FFF, 0xFF_7FFF, 0xFF_FF7F, 0x01_0000, 0xFE_FFFF, 0x00_0100, 0x00_FEFF,
];

/// Condition flags for the HG51B169 (`V`, `C`, `Z`, `N`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Flags(u8);

impl Flags {
    /// Overflow flag (`V`).
    pub const V: u8 = 1 << 0;
    /// Carry flag (`C`).
    pub const C: u8 = 1 << 1;
    /// Zero flag (`Z`).
    pub const Z: u8 = 1 << 2;
    /// Negative flag (`N`).
    pub const N: u8 = 1 << 3;

    /// Raw 4-bit mask (`bit 0 = V, 1 = C, 2 = Z, 3 = N`).
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0 & 0x0F
    }

    /// Construct flags from raw bits, masking to the low 4 bits.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & 0x0F)
    }

    #[must_use]
    pub const fn overflow(self) -> bool {
        self.0 & Self::V != 0
    }

    #[must_use]
    pub const fn carry(self) -> bool {
        self.0 & Self::C != 0
    }

    #[must_use]
    pub const fn zero(self) -> bool {
        self.0 & Self::Z != 0
    }

    #[must_use]
    pub const fn negative(self) -> bool {
        self.0 & Self::N != 0
    }

    /// Select flag by `SKIP` subform (`0 = V, 1 = C, 2 = Z, 3 = N`).
    #[must_use]
    pub const fn by_skip_subform(self, subform: u8) -> bool {
        match subform & 3 {
            0 => self.overflow(),
            1 => self.carry(),
            2 => self.zero(),
            _ => self.negative(),
        }
    }

    pub const fn set_zn(&mut self, value24: u32) {
        let mut bits = self.0 & !(Self::Z | Self::N);
        if value24 & MASK_24 == 0 {
            bits |= Self::Z;
        }
        if value24 & SIGN_24 != 0 {
            bits |= Self::N;
        }
        self.0 = bits;
    }

    #[allow(clippy::fn_params_excessive_bools)] // Four architectural status flags (V, C, Z, N).
    pub const fn set_all(&mut self, v: bool, c: bool, z: bool, n: bool) {
        let mut bits = 0u8;
        if v {
            bits |= Self::V;
        }
        if c {
            bits |= Self::C;
        }
        if z {
            bits |= Self::Z;
        }
        if n {
            bits |= Self::N;
        }
        self.0 = bits;
    }
}

/// Sign-extend a 24-bit unsigned value to `i32`.
#[must_use]
pub const fn sign_extend_24(value: u32) -> i32 {
    let [b0, b1, b2, _] = value.to_le_bytes();
    let sign = if b2 & 0x80 != 0 { 0xFF } else { 0x00 };
    i32::from_le_bytes([b0, b1, b2, sign])
}

/// Sign-extend the low 8 bits of `value` into a 24-bit unsigned value (`SXB`).
#[must_use]
pub const fn sign_extend_byte(value: u32) -> u32 {
    let [b0, ..] = value.to_le_bytes();
    let fill = if b0 & 0x80 != 0 { 0xFF } else { 0x00 };
    u32::from_le_bytes([b0, fill, fill, 0])
}

/// Sign-extend the low 16 bits of `value` into a 24-bit unsigned value (`SXW`).
#[must_use]
pub const fn sign_extend_word(value: u32) -> u32 {
    let [b0, b1, ..] = value.to_le_bytes();
    let fill = if b1 & 0x80 != 0 { 0xFF } else { 0x00 };
    u32::from_le_bytes([b0, b1, fill, 0])
}

/// Pre-shift `A` left by `0 / 1 / 8 / 16` bits, retaining up to 32 bits for
/// arithmetic per the Mesen2 reference contract (`cx4.rs` note 2).
#[must_use]
pub const fn preshift_a(a: u32, subform: u8) -> u32 {
    let shift = match subform & 3 {
        0 => ALU_SHIFTS[0],
        1 => ALU_SHIFTS[1],
        2 => ALU_SHIFTS[2],
        _ => ALU_SHIFTS[3],
    };
    (a & MASK_24).wrapping_shl(shift)
}

/// 32-bit wrapping add with 24-bit result and Mesen2 flag contract (`cx4.rs` note 2).
#[must_use]
pub const fn add(lhs: u32, rhs: u32, flags: &mut Flags) -> u32 {
    let res = lhs.wrapping_add(rhs);
    let c = res > MASK_24;
    let v = ((lhs ^ rhs) & SIGN_24) == 0 && ((lhs ^ res) & SIGN_24) != 0;
    let truncated = res & MASK_24;
    let z = truncated == 0;
    let n = (res & SIGN_24) != 0;
    flags.set_all(v, c, z, n);
    truncated
}

/// 32-bit wrapping subtract / compare with 24-bit result and Mesen2 flag
/// contract (`cx4.rs` note 2).
#[must_use]
pub const fn sub(minuend: u32, subtrahend: u32, flags: &mut Flags) -> u32 {
    let res = minuend.wrapping_sub(subtrahend);
    let c = (res & 0x8000_0000) == 0;
    let v = ((minuend ^ subtrahend) & SIGN_24) == 0 && ((minuend ^ res) & SIGN_24) != 0;
    let z = res == 0;
    let n = (res & SIGN_24) != 0;
    flags.set_all(v, c, z, n);
    res & MASK_24
}

/// Signed 24×24 multiply returning `(mul_hi, mul_lo)` as two 24-bit halves
/// (`cx4.rs` note 2). Does not alter flags.
#[must_use]
pub const fn multiply_signed_24(lhs: u32, rhs: u32) -> (u32, u32) {
    #[allow(clippy::cast_lossless)]
    let product = (sign_extend_24(lhs) as i64) * (sign_extend_24(rhs) as i64);
    let bytes = product.to_le_bytes();
    let lo = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]);
    let hi = u32::from_le_bytes([bytes[3], bytes[4], bytes[5], 0]);
    (hi, lo)
}

/// Logical right shift on the 24-bit lane (`cx4.rs` note 2).
/// Counts `24..=31` preserve `A` while still updating `Z` and `N`.
#[must_use]
pub const fn shift_right_logical(a: u32, operand: u32, flags: &mut Flags) -> u32 {
    let count = operand & 0x1F;
    let res = if count < 24 {
        (a & MASK_24) >> count
    } else {
        a & MASK_24
    };
    flags.set_zn(res);
    res
}

/// Arithmetic right shift on the 24-bit lane (`cx4.rs` note 2).
/// Counts `24..=31` preserve `A` while still updating `Z` and `N`.
#[must_use]
pub const fn shift_right_arith(a: u32, operand: u32, flags: &mut Flags) -> u32 {
    let count = operand & 0x1F;
    let res = if count < 24 {
        let shifted = sign_extend_24(a) >> count;
        let [b0, b1, b2, _] = shifted.to_le_bytes();
        u32::from_le_bytes([b0, b1, b2, 0])
    } else {
        a & MASK_24
    };
    flags.set_zn(res);
    res
}

/// 24-bit rotate right (`cx4.rs` note 2).
/// Counts `24..=31` preserve `A` while still updating `Z` and `N`.
#[must_use]
pub const fn rotate_right(a: u32, operand: u32, flags: &mut Flags) -> u32 {
    let count = operand & 0x1F;
    let val = a & MASK_24;
    let res = if count == 0 || count >= 24 {
        val
    } else {
        ((val >> count) | val.wrapping_shl(24 - count)) & MASK_24
    };
    flags.set_zn(res);
    res
}

/// Logical left shift on the 24-bit lane (`cx4.rs` note 2).
/// Counts `24..=31` preserve `A` while still updating `Z` and `N`.
#[must_use]
pub const fn shift_left_logical(a: u32, operand: u32, flags: &mut Flags) -> u32 {
    let count = operand & 0x1F;
    let res = if count < 24 {
        a.wrapping_shl(count) & MASK_24
    } else {
        a & MASK_24
    };
    flags.set_zn(res);
    res
}

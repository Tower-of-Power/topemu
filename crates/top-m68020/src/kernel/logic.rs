// SPDX-License-Identifier: MPL-2.0
//! Logical, test, shift, and rotate operations for the 68EC020.
//!
//! # Behaviour and quirks
//!
//! 1. `AND`, `OR`, `EOR`, `NOT`, and `TST` preserve `X`, clear `V` and `C`,
//!    and update `N` and `Z` from the sized result. Byte and word writes to
//!    a data register preserve upper unwritten bits. (Official \[2], pp. 4-15,
//!    4-100, 4-148, 4-150, 4-192.)
//! 2. `ANDI`/`ORI`/`EORI` to `CCR` affect only bits `4..=0`; to `SR` they
//!    are masked with [`SR_MASK`]. (Official \[2], pp. 4-20, 4-104, 4-155,
//!    6-2, 6-10, 6-27.)
//! 3. Register shift and rotate counts are taken modulo 64 (`0..=63`);
//!    memory forms always operate on a 16-bit word with count 1.
//!    (Official \[2], pp. 4-21, 4-113, 4-160, 4-163.)
//! 4. On count 0, `ASL`, `ASR`, `LSL`, `LSR`, `ROL`, and `ROR` clear `C` and
//!    `V` and leave `X` unchanged; `ROXL` and `ROXR` copy `X` into `C`, clear
//!    `V`, and leave `X` unchanged. All update `N` and `Z` from the operand.
//!    (Official \[2], pp. 4-22, 4-114, 4-161, 4-164.)
//! 5. For nonzero `ASL`, `V` is set if the most significant bit changed at
//!    any point during the shift, and `X = C` is the last bit shifted out
//!    (0 when `count > width`). For `ASR`, `X = C` is the sign bit when
//!    `count >= width` and `V` always clears. For `LSL` and `LSR`, `X = C = 0`
//!    when `count > width` and `V` always clears. (Official \[2], pp. 4-21–4-22,
//!    4-113–4-114.)
//! 6. For nonzero `ROL`/`ROR`, `X` is unchanged, `V` clears, and `C` is the
//!    last bit rotated out (bit 0 of the result for `ROL`, MSB of the result
//!    for `ROR`), even when `count` is a multiple of the operand width.
//!    (Official \[2], pp. 4-160–4-161.)
//! 7. For nonzero `ROXL`/`ROXR`, the operand and `X` form a `(width + 1)`-bit
//!    ring; after `count` steps, `C = X` and `V` clears.
//!    (Official \[2], pp. 4-163–4-164.)
//!
//! # References
//!
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).

use crate::ea::Size;
use crate::kernel::data_move::{nz_flags, write_sized};
use crate::state::{CCR_C, CCR_V, CCR_X, SR_MASK};

const fn size_bits(size: Size) -> u32 {
    match size {
        Size::Byte => 8,
        Size::Word => 16,
        Size::Long => 32,
    }
}

/// `AND` or `ANDI`: `dst & src`, keeps `X`, clears `V`/`C`.
#[must_use]
pub const fn and(dst: u32, src: u32, size: Size, ccr: u16) -> (u32, u16) {
    let result = (dst & src) & size.mask();
    (write_sized(dst, result, size), nz_flags(result, size, ccr))
}

/// `OR` or `ORI`: `dst | src`, keeps `X`, clears `V`/`C`.
#[must_use]
pub const fn or(dst: u32, src: u32, size: Size, ccr: u16) -> (u32, u16) {
    let result = (dst | src) & size.mask();
    (write_sized(dst, result, size), nz_flags(result, size, ccr))
}

/// `EOR` or `EORI`: `dst ^ src`, keeps `X`, clears `V`/`C`.
#[must_use]
pub const fn eor(dst: u32, src: u32, size: Size, ccr: u16) -> (u32, u16) {
    let result = (dst ^ src) & size.mask();
    (write_sized(dst, result, size), nz_flags(result, size, ccr))
}

/// `NOT`: bitwise complement of the sized bits, keeps `X`, clears `V`/`C`.
#[must_use]
pub const fn not(dst: u32, size: Size, ccr: u16) -> (u32, u16) {
    let result = (!dst) & size.mask();
    (write_sized(dst, result, size), nz_flags(result, size, ccr))
}

/// `TST`: updates `N`/`Z`, clears `V`/`C`, keeps `X`.
#[must_use]
pub const fn tst(value: u32, size: Size, ccr: u16) -> u16 {
    nz_flags(value, size, ccr)
}

/// `ANDI #imm, CCR`.
#[must_use]
pub const fn andi_ccr(sr: u16, imm: u8) -> u16 {
    (sr & 0xFFE0) | ((sr & (imm as u16)) & 0x001F)
}

/// `ORI #imm, CCR`.
#[must_use]
pub const fn ori_ccr(sr: u16, imm: u8) -> u16 {
    (sr & 0xFFE0) | ((sr | (imm as u16)) & 0x001F)
}

/// `EORI #imm, CCR`.
#[must_use]
pub const fn eori_ccr(sr: u16, imm: u8) -> u16 {
    (sr & 0xFFE0) | ((sr ^ (imm as u16)) & 0x001F)
}

/// `ANDI #imm, SR`.
#[must_use]
pub const fn andi_sr(sr: u16, imm: u16) -> u16 {
    (sr & imm) & SR_MASK
}

/// `ORI #imm, SR`.
#[must_use]
pub const fn ori_sr(sr: u16, imm: u16) -> u16 {
    (sr | imm) & SR_MASK
}

/// `EORI #imm, SR`.
#[must_use]
pub const fn eori_sr(sr: u16, imm: u16) -> u16 {
    (sr ^ imm) & SR_MASK
}

/// `ASL`: arithmetic shift left by `count & 63`.
#[must_use]
pub const fn asl(dst: u32, count: u32, size: Size, ccr: u16) -> (u32, u16) {
    let mask = size.mask();
    let sign = size.sign_bit();
    let mut value = dst & mask;
    let steps = count & 63;
    if steps == 0 {
        return (write_sized(dst, value, size), nz_flags(value, size, ccr));
    }
    let mut carry = false;
    let mut overflow = false;
    let mut i = 0;
    while i < steps {
        let prev_sign = value & sign != 0;
        carry = prev_sign;
        value = (value << 1) & mask;
        if (value & sign != 0) != prev_sign {
            overflow = true;
        }
        i += 1;
    }
    let flags = nz_flags(value, size, 0)
        | if overflow { CCR_V } else { 0 }
        | if carry { CCR_C | CCR_X } else { 0 };
    (write_sized(dst, value, size), flags)
}

/// `ASR`: arithmetic shift right by `count & 63`.
#[must_use]
pub const fn asr(dst: u32, count: u32, size: Size, ccr: u16) -> (u32, u16) {
    let mask = size.mask();
    let sign = size.sign_bit();
    let mut value = dst & mask;
    let steps = count & 63;
    if steps == 0 {
        return (write_sized(dst, value, size), nz_flags(value, size, ccr));
    }
    let fill = if value & sign != 0 { sign } else { 0 };
    let mut carry = false;
    let mut i = 0;
    while i < steps {
        carry = value & 1 != 0;
        value = (value >> 1) | fill;
        i += 1;
    }
    let flags = nz_flags(value, size, 0) | if carry { CCR_C | CCR_X } else { 0 };
    (write_sized(dst, value, size), flags)
}

/// `LSL`: logical shift left by `count & 63`.
#[must_use]
pub const fn lsl(dst: u32, count: u32, size: Size, ccr: u16) -> (u32, u16) {
    let mask = size.mask();
    let width = size_bits(size);
    let value = dst & mask;
    let steps = count & 63;
    if steps == 0 {
        return (write_sized(dst, value, size), nz_flags(value, size, ccr));
    }
    let (result, carry) = if steps < width {
        ((value << steps) & mask, (value >> (width - steps)) & 1 != 0)
    } else if steps == width {
        (0, value & 1 != 0)
    } else {
        (0, false)
    };
    let flags = nz_flags(result, size, 0) | if carry { CCR_C | CCR_X } else { 0 };
    (write_sized(dst, result, size), flags)
}

/// `LSR`: logical shift right by `count & 63`.
#[must_use]
pub const fn lsr(dst: u32, count: u32, size: Size, ccr: u16) -> (u32, u16) {
    let mask = size.mask();
    let width = size_bits(size);
    let value = dst & mask;
    let steps = count & 63;
    if steps == 0 {
        return (write_sized(dst, value, size), nz_flags(value, size, ccr));
    }
    let (result, carry) = if steps < width {
        (value >> steps, (value >> (steps - 1)) & 1 != 0)
    } else if steps == width {
        (0, value & size.sign_bit() != 0)
    } else {
        (0, false)
    };
    let flags = nz_flags(result, size, 0) | if carry { CCR_C | CCR_X } else { 0 };
    (write_sized(dst, result, size), flags)
}

/// `ROL`: rotate left by `count & 63`.
#[must_use]
pub const fn rol(dst: u32, count: u32, size: Size, ccr: u16) -> (u32, u16) {
    let width = size_bits(size);
    let mask = size.mask();
    let value = dst & mask;
    let steps = count & 63;
    if steps == 0 {
        return (write_sized(dst, value, size), nz_flags(value, size, ccr));
    }
    let rot = steps % width;
    let result = if rot == 0 {
        value
    } else {
        ((value << rot) | (value >> (width - rot))) & mask
    };
    let carry = result & 1 != 0;
    let flags = nz_flags(result, size, ccr) | if carry { CCR_C } else { 0 };
    (write_sized(dst, result, size), flags)
}

/// `ROR`: rotate right by `count & 63`.
#[must_use]
pub const fn ror(dst: u32, count: u32, size: Size, ccr: u16) -> (u32, u16) {
    let width = size_bits(size);
    let mask = size.mask();
    let value = dst & mask;
    let steps = count & 63;
    if steps == 0 {
        return (write_sized(dst, value, size), nz_flags(value, size, ccr));
    }
    let rot = steps % width;
    let result = if rot == 0 {
        value
    } else {
        ((value >> rot) | (value << (width - rot))) & mask
    };
    let carry = result & size.sign_bit() != 0;
    let flags = nz_flags(result, size, ccr) | if carry { CCR_C } else { 0 };
    (write_sized(dst, result, size), flags)
}

/// `ROXL`: rotate left through `X` by `count & 63`.
#[must_use]
pub const fn roxl(dst: u32, count: u32, size: Size, ccr: u16) -> (u32, u16) {
    let width = size_bits(size);
    let mask = size.mask();
    let sign = size.sign_bit();
    let mut value = dst & mask;
    let mut x = ccr & CCR_X != 0;
    let steps = (count & 63) % (width + 1);
    let mut i = 0;
    while i < steps {
        let next_x = value & sign != 0;
        value = ((value << 1) | if x { 1 } else { 0 }) & mask;
        x = next_x;
        i += 1;
    }
    let flags = nz_flags(value, size, 0) | if x { CCR_C | CCR_X } else { 0 };
    (write_sized(dst, value, size), flags)
}

/// `ROXR`: rotate right through `X` by `count & 63`.
#[must_use]
pub const fn roxr(dst: u32, count: u32, size: Size, ccr: u16) -> (u32, u16) {
    let width = size_bits(size);
    let mask = size.mask();
    let sign = size.sign_bit();
    let mut value = dst & mask;
    let mut x = ccr & CCR_X != 0;
    let steps = (count & 63) % (width + 1);
    let mut i = 0;
    while i < steps {
        let next_x = value & 1 != 0;
        value = (value >> 1) | if x { sign } else { 0 };
        x = next_x;
        i += 1;
    }
    let flags = nz_flags(value, size, 0) | if x { CCR_C | CCR_X } else { 0 };
    (write_sized(dst, value, size), flags)
}

/// Shift or rotate family, common to register and memory operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShiftKind {
    /// `ASd`.
    Arithmetic,
    /// `LSd`.
    Logical,
    /// `ROXd`.
    RotateExtend,
    /// `ROd`.
    Rotate,
}

impl ShiftKind {
    pub(crate) const fn apply(
        self,
        left: bool,
        dst: u32,
        count: u32,
        size: Size,
        ccr: u16,
    ) -> (u32, u16) {
        match (self, left) {
            (Self::Arithmetic, true) => asl(dst, count, size, ccr),
            (Self::Arithmetic, false) => asr(dst, count, size, ccr),
            (Self::Logical, true) => lsl(dst, count, size, ccr),
            (Self::Logical, false) => lsr(dst, count, size, ccr),
            (Self::RotateExtend, true) => roxl(dst, count, size, ccr),
            (Self::RotateExtend, false) => roxr(dst, count, size, ccr),
            (Self::Rotate, true) => rol(dst, count, size, ccr),
            (Self::Rotate, false) => ror(dst, count, size, ccr),
        }
    }
}

/// Executes a 1-bit memory word shift or rotate (`kind`, `left`).
#[must_use]
pub const fn shift_memory(value: u16, kind: ShiftKind, left: bool, ccr: u16) -> (u16, u16) {
    let (result, flags) = kind.apply(left, value as u32, 1, Size::Word, ccr);
    let [_, _, high, low] = result.to_be_bytes();
    (u16::from_be_bytes([high, low]), flags)
}

#[cfg(test)]
mod tests;

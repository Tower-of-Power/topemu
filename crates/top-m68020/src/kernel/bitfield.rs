// SPDX-License-Identifier: MPL-2.0
//! Operand-only bit-field operations for the 68EC020.
//!
//! # Behaviour and quirks
//!
//! 1. Bit zero is the most significant bit. A register offset wraps modulo
//!    32, including when a field crosses the end of the register. A memory
//!    offset is signed. It advances the base byte by the offset divided by
//!    eight, rounded down, and selects a starting bit within that byte.
//!    Fields are 1 to 32 bits wide and can span up to five bytes. The width
//!    is taken modulo 32, with zero meaning 32. (Official [2], section 3.1.6
//!    and pp. 4-33 to 4-52.)
//! 2. N comes from the field's leading bit and Z is set for a zero field.
//!    BFCHG, BFCLR and BFSET test the old field; BFINS tests the inserted
//!    field. V and C clear and X survives. BFEXTS sign-extends the field;
//!    BFEXTU zero-extends it. (Official [2], pp. 4-33 to 4-52.)
//! 3. BFFFO returns the original offset plus the index of the first set
//!    bit, or the offset plus the width when no bit is set. The result is a
//!    32-bit sum. The register offset wraps only when selecting the field.
//!    (Official [2], pp. 4-43 to 4-45, and medium confidence, single source [9] lines
//!    9137–9147 and 9171–9174 for the original register offset.)
//!
//! [2] Motorola, *M68000 Family Programmer's Reference Manual*, rev. 1.
//! [9] `WinUAE`, `gencpu.cpp` at
//! `07491870b61a20a4b6febf977dacbc2bec25437e`.

use crate::state::{CCR_N, CCR_X, CCR_Z};

const fn field_width(width: u8) -> u32 {
    ((width.wrapping_sub(1) & 31) + 1) as u32
}

const fn mask(width: u8) -> u32 {
    u32::MAX >> (32 - field_width(width))
}

const fn flags(value: u32, width: u8, ccr: u16) -> u16 {
    let sign_bit = 1 << (field_width(width) - 1);
    let status = if value == 0 {
        CCR_Z
    } else if value & sign_bit != 0 {
        CCR_N
    } else {
        0
    };
    (ccr & CCR_X) | status
}

/// Extract a wrapped register field, right-aligned in the result.
#[must_use]
pub const fn register_field(register: u32, offset: u32, width: u8) -> u32 {
    register.rotate_left(offset) >> (32 - field_width(width))
}

/// Replace a wrapped register field with the low bits of `field`.
#[must_use]
pub const fn replace_register_field(register: u32, offset: u32, width: u8, field: u32) -> u32 {
    let shift = 32 - field_width(width);
    let left_mask = u32::MAX << shift;
    let rotated = register.rotate_left(offset);
    ((rotated & !left_mask) | ((field & mask(width)) << shift)).rotate_right(offset)
}

/// Split a signed memory bit offset into the byte displacement from the
/// effective address and the starting bit in that byte.
#[must_use]
pub const fn memory_offset(offset: i32) -> (i32, u8) {
    let [.., low] = offset.to_be_bytes();
    (offset >> 3, low & 7)
}

fn memory_window(bytes: &[u8], offset: u8, width: u8) -> Option<(u64, u32)> {
    let end = u32::from(offset) + field_width(width);
    if offset >= 8 || bytes.len() > 5 || bytes.len() < end.div_ceil(8) as usize {
        return None;
    }
    let mut window = [0; 8];
    window[..bytes.len()].copy_from_slice(bytes);
    Some((u64::from_be_bytes(window), 64 - end))
}

/// Extract a right-aligned field from up to five bytes at the byte
/// displacement from [`memory_offset`]. Returns `None` if the bit offset
/// is outside the first byte or the slice cannot contain the field.
#[must_use]
pub fn memory_field(bytes: &[u8], offset: u8, width: u8) -> Option<u32> {
    let (window, shift) = memory_window(bytes, offset, width)?;
    u32::try_from((window >> shift) & u64::from(mask(width))).ok()
}

/// Replace a field in a memory slice. The returned array contains the
/// replacement bytes in its `bytes.len()` prefix. Bits outside the field
/// retain their input values. The remaining array elements are zero.
#[must_use]
pub fn replace_memory_field(bytes: &[u8], offset: u8, width: u8, field: u32) -> Option<[u8; 5]> {
    let (window, shift) = memory_window(bytes, offset, width)?;
    let mask = u64::from(mask(width));
    let replaced = (window & !(mask << shift)) | ((u64::from(field) & mask) << shift);
    let [first, second, third, fourth, fifth, ..] = replaced.to_be_bytes();
    Some([first, second, third, fourth, fifth])
}

/// BFEXTU or BFEXTS on a right-aligned field.
#[must_use]
pub const fn extract(field: u32, width: u8, signed: bool, ccr: u16) -> (u32, u16) {
    let field = field & mask(width);
    let status = flags(field, width, ccr);
    let extended = if signed && status & CCR_N != 0 {
        field | !mask(width)
    } else {
        field
    };
    (extended, status)
}

/// BFTST on a right-aligned field.
#[must_use]
pub const fn test(field: u32, width: u8, ccr: u16) -> u16 {
    flags(field & mask(width), width, ccr)
}

/// BFCHG on a right-aligned field.
#[must_use]
pub const fn change(field: u32, width: u8, ccr: u16) -> (u32, u16) {
    (mask(width) & !field, test(field, width, ccr))
}

/// BFCLR on a right-aligned field.
#[must_use]
pub const fn clear(field: u32, width: u8, ccr: u16) -> (u32, u16) {
    (0, test(field, width, ccr))
}

/// BFSET on a right-aligned field.
#[must_use]
pub const fn set(field: u32, width: u8, ccr: u16) -> (u32, u16) {
    (mask(width), test(field, width, ccr))
}

/// BFINS replaces the entire right-aligned destination field with the low
/// bits of the source. Flags describe the inserted bits.
#[must_use]
pub const fn insert(_dst_field: u32, src: u32, width: u8, ccr: u16) -> (u32, u16) {
    extract(src, width, false, ccr)
}

/// BFFFO on a right-aligned field. The offset is the original instruction
/// operand, before applying register wrap or splitting a memory offset.
#[must_use]
pub const fn find_first_one(field: u32, offset: u32, width: u8, ccr: u16) -> (u32, u16) {
    let field = field & mask(width);
    let index = field.leading_zeros() - (32 - field_width(width));
    (offset.wrapping_add(index), flags(field, width, ccr))
}

#[cfg(test)]
mod tests;

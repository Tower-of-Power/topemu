// SPDX-License-Identifier: MPL-2.0
//! Integer arithmetic and comparison operations for the 68EC020.
//!
//! # Behaviour and quirks
//!
//! 1. `ADD`, `ADDI`, `ADDQ` (non-`An`), `SUB`, `SUBI`, `SUBQ` (non-`An`),
//!    and `NEG` compute `N`, `Z`, `V`, `C`, and set `X = C`. Byte and word
//!    writes to a data register preserve upper unwritten bits.
//!    (Official \[2], pp. 4-4, 4-8, 4-10, 4-139, 4-174, 4-178, 4-180.)
//! 2. `ADDA`, `SUBA`, `ADDQ` to `An`, and `SUBQ` to `An` sign-extend a word
//!    source to 32 bits, operate across all 32 bits, and leave every flag
//!    unchanged. (Official \[2], pp. 4-6, 4-10, 4-176, 4-180.)
//! 3. `ADDX`, `SUBX`, and `NEGX` include incoming `X` in the operation,
//!    set `X = C`, clear `Z` when the sized result is nonzero, and leave
//!    `Z` unchanged when the sized result is zero. (Official \[2], pp. 4-12,
//!    4-143, 4-182.)
//! 4. `CMP`, `CMPI`, `CMPM`, and `CMPA` compute `dst - src` and update
//!    `N`, `Z`, `V`, and `C` while leaving `X` unchanged. `CMPA.W`
//!    sign-extends the source word to 32 bits before comparing with the full
//!    address register. (Official \[2], pp. 4-76 to 4-82.)
//! 5. `ADDQ`/`SUBQ` encode an immediate count of 8 as `000`.
//!    (Official \[2], pp. 4-10, 4-180.)
//!
//! # References
//!
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).

use crate::ea::{Size, sign_extend_word};
use crate::kernel::data_move::write_sized;
use crate::state::{CCR_C, CCR_N, CCR_V, CCR_X, CCR_Z};

/// Decodes the 3-bit immediate count of `ADDQ`/`SUBQ` (`0` means `8`).
#[must_use]
pub const fn quick_imm(bits: u16) -> u32 {
    let field = bits & 7;
    if field == 0 { 8 } else { field as u32 }
}

const fn sign_ext_if_word(value: u32, size: Size) -> u32 {
    match size {
        Size::Word => {
            let [_, _, high, low] = value.to_be_bytes();
            sign_extend_word(u16::from_be_bytes([high, low]))
        }
        Size::Byte | Size::Long => value,
    }
}

const fn add_core(
    dst: u32,
    src: u32,
    carry_in: u32,
    size: Size,
    ccr: u16,
    sticky_z: bool,
) -> (u32, u16) {
    let mask = size.mask();
    let sign = size.sign_bit();
    let lhs = dst & mask;
    let rhs = src & mask;
    let wide = (lhs as u64) + (rhs as u64) + (carry_in as u64);
    let [.., b0, b1, b2, b3] = wide.to_be_bytes();
    let result = u32::from_be_bytes([b0, b1, b2, b3]) & mask;
    let carry = wide > (mask as u64);
    let overflow = (!(lhs ^ rhs) & (lhs ^ result) & sign) != 0;
    let zero = if result == 0 {
        if sticky_z { ccr & CCR_Z } else { CCR_Z }
    } else {
        0
    };
    let flags = zero
        | if result & sign != 0 { CCR_N } else { 0 }
        | if overflow { CCR_V } else { 0 }
        | if carry { CCR_C | CCR_X } else { 0 };
    (write_sized(dst, result, size), flags)
}

const fn sub_core(
    dst: u32,
    src: u32,
    borrow_in: u32,
    size: Size,
    ccr: u16,
    sticky_z: bool,
    keep_x: bool,
) -> (u32, u16) {
    let mask = size.mask();
    let sign = size.sign_bit();
    let lhs = dst & mask;
    let rhs = src & mask;
    let subtrahend = (rhs as u64) + (borrow_in as u64);
    let borrow = subtrahend > (lhs as u64);
    let result = lhs.wrapping_sub(rhs).wrapping_sub(borrow_in) & mask;
    let overflow = ((lhs ^ rhs) & (lhs ^ result) & sign) != 0;
    let zero = if result == 0 {
        if sticky_z { ccr & CCR_Z } else { CCR_Z }
    } else {
        0
    };
    let x_flag = if keep_x {
        ccr & CCR_X
    } else if borrow {
        CCR_X
    } else {
        0
    };
    let flags = x_flag
        | zero
        | if result & sign != 0 { CCR_N } else { 0 }
        | if overflow { CCR_V } else { 0 }
        | if borrow { CCR_C } else { 0 };
    (write_sized(dst, result, size), flags)
}

/// `ADD`, `ADDI`, or `ADDQ` (non-`An`): `dst + src`.
#[must_use]
pub const fn add(dst: u32, src: u32, size: Size, ccr: u16) -> (u32, u16) {
    add_core(dst, src, 0, size, ccr, false)
}

/// `ADDA` or `ADDQ` to `An`: word sources sign-extend; flags untouched.
#[must_use]
pub const fn adda(dst: u32, src: u32, size: Size) -> u32 {
    dst.wrapping_add(sign_ext_if_word(src, size))
}

/// `ADDX`: `dst + src + X` with cumulative `Z`.
#[must_use]
pub const fn addx(dst: u32, src: u32, size: Size, ccr: u16) -> (u32, u16) {
    let carry_in = if ccr & CCR_X != 0 { 1 } else { 0 };
    add_core(dst, src, carry_in, size, ccr, true)
}

/// `SUB`, `SUBI`, or `SUBQ` (non-`An`): `dst - src`.
#[must_use]
pub const fn sub(dst: u32, src: u32, size: Size, ccr: u16) -> (u32, u16) {
    sub_core(dst, src, 0, size, ccr, false, false)
}

/// `SUBA` or `SUBQ` to `An`: word sources sign-extend; flags untouched.
#[must_use]
pub const fn suba(dst: u32, src: u32, size: Size) -> u32 {
    dst.wrapping_sub(sign_ext_if_word(src, size))
}

/// `SUBX`: `dst - src - X` with cumulative `Z`.
#[must_use]
pub const fn subx(dst: u32, src: u32, size: Size, ccr: u16) -> (u32, u16) {
    let borrow_in = if ccr & CCR_X != 0 { 1 } else { 0 };
    sub_core(dst, src, borrow_in, size, ccr, true, false)
}

/// `CMP`, `CMPI`, or `CMPM`: flags for `dst - src`, preserving `X`.
#[must_use]
pub const fn cmp(dst: u32, src: u32, size: Size, ccr: u16) -> u16 {
    let (_, flags) = sub_core(dst, src, 0, size, ccr, false, true);
    flags
}

/// `CMPA`: sign-extends `.W` source to 32 bits, compares with `An`, keeps `X`.
#[must_use]
pub const fn cmpa(dst: u32, src: u32, size: Size, ccr: u16) -> u16 {
    cmp(dst, sign_ext_if_word(src, size), Size::Long, ccr)
}

/// `NEG`: `0 - dst`.
#[must_use]
pub const fn neg(dst: u32, size: Size, ccr: u16) -> (u32, u16) {
    let (negated, flags) = sub_core(0, dst, 0, size, ccr, false, false);
    (write_sized(dst, negated, size), flags)
}

/// `NEGX`: `0 - dst - X` with cumulative `Z`.
#[must_use]
pub const fn negx(dst: u32, size: Size, ccr: u16) -> (u32, u16) {
    let borrow_in = if ccr & CCR_X != 0 { 1 } else { 0 };
    let (negated, flags) = sub_core(0, dst, borrow_in, size, ccr, true, false);
    (write_sized(dst, negated, size), flags)
}

#[cfg(test)]
mod tests;

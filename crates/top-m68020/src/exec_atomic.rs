// SPDX-License-Identifier: MPL-2.0
//! Execution of `CAS`, `CAS2`, `TAS`, `CHK`, `CHK2` and `CMP2` for the
//! MC68EC020.
//!
//! The CPU sequencer owns the read-modify-write lock. These helpers
//! implement the operand semantics, condition-code rules and trap decisions.
//!
//! # Behaviour and quirks
//!
//! 1. `TAS` tests a byte operand (`N`, `Z`; clears `V` and `C`; leaves
//!    `X` unchanged) and sets bit 7. On `Dn`, only the low byte changes.
//!    (Official \[2], p. 4-187.)
//! 2. `CAS` compares the memory destination with `Dc` using `CMP` flags
//!    (`dst - Dc`, `X` unchanged). If equal, `Du` is written to memory;
//!    otherwise the memory value is copied into the sized low portion of
//!    `Dc`. Neither instruction writes on failure on the 68020. `CAS2`
//!    compares operand 1 first (`CCR` from `dst1 - Dc1`): if equal, it
//!    compares operand 2 (`CCR` from `dst2 - Dc2`) and writes both `Du1`
//!    and `Du2` when equal; if either compare fails, neither memory
//!    destination changes, operand 2 is still read on first-compare
//!    failure, both `Dc1` and `Dc2` receive the read values, and `CCR`
//!    reflects the failing compare. If the two compare registers alias,
//!    the first operand wins. (Official \[1] §5.3.3, p. 5-39, §8.2.16,
//!    p. 8-38 and \[2], pp. 4-66 to 4-68.)
//! 3. `CHK` (word or long) traps with vector 6 if signed `Dn < 0` (`N=1`)
//!    or signed `Dn > bound` (`N=0`). `Z`, `V` and `C` are undefined by
//!    the manual and cleared here; `X` is unchanged. (Official \[2],
//!    p. 4-70.)
//! 4. `CHK2` and `CMP2` read the lower bound followed by the upper bound
//!    at `<ea>` and `<ea> + size`. For `An`, bounds are sign-extended to
//!    32 bits and compared against all 32 bits of `An`. `Z` is set if the
//!    value equals either bound; `C` is set if the value lies outside the
//!    closed modular interval `[lower, upper]` (which handles both signed
//!    and unsigned bounds identically). `N` and `V` are undefined by the
//!    manual and cleared here; `X` is unchanged. `CHK2` raises vector 6
//!    when `C` is set. (Official \[2], pp. 4-72 and 4-83.)
//!
//! # Known unknowns
//!
//! `U-4908` covers chip RAM arbitration.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*
//!   (M68020UM/AD Rev. 2).
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).

use crate::ea::{Effective, Size};
use crate::second::{BoundsCheck, CompareAndSwap, GeneralRegister};
use crate::state::{CCR_C, CCR_N, CCR_V, CCR_X, CCR_Z, Registers};

/// Outcome of `CHK` or `CHK2`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckOutcome {
    /// Value was within bounds (or instruction was `CMP2`).
    Ok,
    /// Value was outside bounds; take vector 6 (`CHK`) with format `$2`.
    TrapChk,
}

/// Error returned when an instruction receives an unsupported size or
/// effective address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RmwCheckError {
    /// Operand size is invalid for the instruction.
    InvalidSize,
    /// Effective address is invalid for the instruction.
    InvalidTarget,
}

fn read_sized<F: FnMut(u32, Option<u8>) -> u8>(address: u32, size: Size, access: &mut F) -> u32 {
    let mut out = 0u32;
    for idx in 0..size.bytes() {
        out = (out << 8) | u32::from(access(address.wrapping_add(idx), None));
    }
    out
}

fn write_sized<F: FnMut(u32, Option<u8>) -> u8>(
    address: u32,
    size: Size,
    value: u32,
    access: &mut F,
) {
    let bytes = value.to_be_bytes();
    let skip = usize::try_from(4 - size.bytes()).unwrap_or(0);
    for (idx, &byte) in bytes[skip..].iter().enumerate() {
        let delta = u32::try_from(idx).unwrap_or(0);
        let _ = access(address.wrapping_add(delta), Some(byte));
    }
}

fn replace_sized(reg: u32, size: Size, value: u32) -> u32 {
    let mask = size.mask();
    (reg & !mask) | (value & mask)
}

fn sign_extend(value: u32, size: Size) -> u32 {
    let sign = size.sign_bit();
    if value & sign != 0 {
        value | !size.mask()
    } else {
        value & size.mask()
    }
}

fn cmp_flags(dst: u32, src: u32, size: Size, ccr: u16) -> u16 {
    let mask = size.mask();
    let sign = size.sign_bit();
    let a = dst & mask;
    let b = src & mask;
    let res = a.wrapping_sub(b) & mask;
    let mut flags = ccr & CCR_X;
    if res == 0 {
        flags |= CCR_Z;
    }
    if res & sign != 0 {
        flags |= CCR_N;
    }
    if ((a ^ b) & (a ^ res)) & sign != 0 {
        flags |= CCR_V;
    }
    if a < b {
        flags |= CCR_C;
    }
    flags
}

pub(crate) fn read_general(registers: &Registers, reg: GeneralRegister) -> u32 {
    let idx = usize::from(reg.number & 7);
    if reg.address {
        registers.a[idx]
    } else {
        registers.d[idx]
    }
}

pub(crate) const fn chk_size(opcode: u16) -> Size {
    if opcode & 0x0080 == 0 {
        Size::Long
    } else {
        Size::Word
    }
}

/// Decodes the operand size of `CAS` / `CAS2` from bits 10..=9
/// (`01` = byte, `10` = word, `11` = long; `00` is reserved).
/// (`CHK2` / `CMP2` use [`Size::from_field`] on `opcode >> 9`.)
#[must_use]
pub const fn cas_size(opcode: u16) -> Option<Size> {
    match (opcode >> 9) & 3 {
        1 => Some(Size::Byte),
        2 => Some(Size::Word),
        3 => Some(Size::Long),
        _ => None,
    }
}

/// Executes `TAS <ea>`.
///
/// # Errors
///
/// Returns [`RmwCheckError::InvalidTarget`] for `An` or immediate.
pub fn execute_tas<F>(
    target: Effective,
    registers: &mut Registers,
    mut access: F,
) -> Result<(), RmwCheckError>
where
    F: FnMut(u32, Option<u8>) -> u8,
{
    let old = match target {
        Effective::DataRegister(reg) => {
            let [.., low] = registers.d[usize::from(reg)].to_be_bytes();
            low
        }
        Effective::Memory(addr) => access(addr, None),
        Effective::AddressRegister(_) | Effective::Immediate(_) => {
            return Err(RmwCheckError::InvalidTarget);
        }
    };
    let mut flags = registers.sr & CCR_X;
    if old == 0 {
        flags |= CCR_Z;
    }
    if old & 0x80 != 0 {
        flags |= CCR_N;
    }
    registers.set_ccr(flags);
    let updated = old | 0x80;
    match target {
        Effective::DataRegister(reg) => {
            let idx = usize::from(reg);
            registers.d[idx] = replace_sized(registers.d[idx], Size::Byte, u32::from(updated));
        }
        Effective::Memory(addr) => {
            let _ = access(addr, Some(updated));
        }
        Effective::AddressRegister(_) | Effective::Immediate(_) => {}
    }
    Ok(())
}

/// Executes `CAS Dc, Du, <ea>`. Returns `true` if the swap succeeded.
///
/// # Errors
///
/// Returns [`RmwCheckError::InvalidTarget`] when `target` is not
/// memory.
pub fn execute_cas<F>(
    size: Size,
    spec: CompareAndSwap,
    target: Effective,
    registers: &mut Registers,
    mut access: F,
) -> Result<bool, RmwCheckError>
where
    F: FnMut(u32, Option<u8>) -> u8,
{
    let Effective::Memory(addr) = target else {
        return Err(RmwCheckError::InvalidTarget);
    };
    let mem_val = read_sized(addr, size, &mut access);
    let success = compare_values(size, (spec, mem_val), None, registers);
    if success {
        let update = registers.d[usize::from(spec.update & 7)];
        write_sized(addr, size, update, &mut access);
    }
    Ok(success)
}

/// Executes `CAS2 Dc1:Dc2, Du1:Du2, (Rn1):(Rn2)`. Returns `true` if both
/// swaps succeeded.
///
/// # Errors
///
/// Returns [`RmwCheckError::InvalidSize`] for [`Size::Byte`].
pub fn execute_cas2<F>(
    size: Size,
    pair1: (GeneralRegister, CompareAndSwap),
    pair2: (GeneralRegister, CompareAndSwap),
    registers: &mut Registers,
    mut access: F,
) -> Result<bool, RmwCheckError>
where
    F: FnMut(u32, Option<u8>) -> u8,
{
    if size == Size::Byte {
        return Err(RmwCheckError::InvalidSize);
    }
    let addr1 = read_general(registers, pair1.0);
    let addr2 = read_general(registers, pair2.0);
    let mem1 = read_sized(addr1, size, &mut access);
    let mem2 = read_sized(addr2, size, &mut access);
    let success = compare_values(size, (pair1.1, mem1), Some((pair2.1, mem2)), registers);
    if success {
        let update1 = registers.d[usize::from(pair1.1.update & 7)];
        let update2 = registers.d[usize::from(pair2.1.update & 7)];
        write_sized(addr1, size, update1, &mut access);
        write_sized(addr2, size, update2, &mut access);
    }
    Ok(success)
}

/// Decide a swap from completed reads. No register is changed until
/// the comparisons are complete, even if an address also names a Dc.
pub(crate) fn compare_values(
    size: Size,
    (first, value): (CompareAndSwap, u32),
    second: Option<(CompareAndSwap, u32)>,
    registers: &mut Registers,
) -> bool {
    let index = usize::from(first.compare & 7);
    let mut flags = cmp_flags(value, registers.d[index], size, registers.sr);
    if let Some((spec, other)) = second {
        let index2 = usize::from(spec.compare & 7);
        if flags & CCR_Z != 0 {
            flags = cmp_flags(other, registers.d[index2], size, registers.sr);
        }
        if flags & CCR_Z == 0 {
            registers.d[index2] = replace_sized(registers.d[index2], size, other);
        }
    }
    registers.set_ccr(flags);
    if flags & CCR_Z == 0 {
        // The first value takes precedence when Dc1 == Dc2.
        registers.d[index] = replace_sized(registers.d[index], size, value);
    }
    flags & CCR_Z != 0
}

/// Executes `CHK.W <ea>, Dn` or `CHK.L <ea>, Dn`.
///
/// # Errors
///
/// Returns [`RmwCheckError::InvalidSize`] for [`Size::Byte`].
pub fn execute_chk(
    opcode: u16,
    size: Size,
    bound: u32,
    registers: &mut Registers,
) -> Result<CheckOutcome, RmwCheckError> {
    if size == Size::Byte {
        return Err(RmwCheckError::InvalidSize);
    }
    let reg = usize::from((opcode >> 9) & 7);
    let raw_val = sign_extend(registers.d[reg], size);
    let raw_bound = sign_extend(bound, size);
    let value = i32::from_be_bytes(raw_val.to_be_bytes());
    let upper = i32::from_be_bytes(raw_bound.to_be_bytes());
    let base = registers.sr & CCR_X;
    if value < 0 {
        registers.set_ccr(base | CCR_N);
        Ok(CheckOutcome::TrapChk)
    } else if value > upper {
        registers.set_ccr(base);
        Ok(CheckOutcome::TrapChk)
    } else {
        registers.set_ccr(base);
        Ok(CheckOutcome::Ok)
    }
}

/// Executes `CHK2 <ea>, Rn` or `CMP2 <ea>, Rn`.
///
/// # Errors
///
/// Returns [`RmwCheckError::InvalidTarget`] when `target` is not
/// memory.
pub fn execute_chk2_cmp2<R: FnMut(u32) -> u8>(
    size: Size,
    spec: BoundsCheck,
    target: Effective,
    registers: &mut Registers,
    mut read_byte: R,
) -> Result<CheckOutcome, RmwCheckError> {
    let Effective::Memory(addr) = target else {
        return Err(RmwCheckError::InvalidTarget);
    };
    let mut access = |a, _| read_byte(a);
    let raw_lower = read_sized(addr, size, &mut access);
    let raw_upper = read_sized(addr.wrapping_add(size.bytes()), size, &mut access);
    Ok(check_pair(size, spec, raw_lower, raw_upper, registers))
}

pub(crate) fn check_pair(
    size: Size,
    spec: BoundsCheck,
    raw_lower: u32,
    raw_upper: u32,
    registers: &mut Registers,
) -> CheckOutcome {
    let (value, lower, upper, cmp_mask) = if spec.register.address {
        (
            read_general(registers, spec.register),
            sign_extend(raw_lower, size),
            sign_extend(raw_upper, size),
            0xFFFF_FFFF,
        )
    } else {
        let mask = size.mask();
        (
            read_general(registers, spec.register) & mask,
            raw_lower & mask,
            raw_upper & mask,
            mask,
        )
    };
    let equal = value == lower || value == upper;
    let out_of_bounds =
        (value.wrapping_sub(lower) & cmp_mask) > (upper.wrapping_sub(lower) & cmp_mask);
    let mut flags = registers.sr & CCR_X;
    if equal {
        flags |= CCR_Z;
    }
    if out_of_bounds {
        flags |= CCR_C;
    }
    registers.set_ccr(flags);
    if spec.trap && out_of_bounds {
        CheckOutcome::TrapChk
    } else {
        CheckOutcome::Ok
    }
}

#[cfg(test)]
mod tests;

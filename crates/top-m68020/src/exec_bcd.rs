// SPDX-License-Identifier: MPL-2.0
//! Execution of packed decimal instructions (`ABCD`, `SBCD`, `NBCD`,
//! `PACK`, `UNPK`) for the MC68EC020.
//!
//! Uses the pure arithmetic kernels in [`crate::kernel::bcd`] and keeps
//! memory access behind caller-supplied closures so the group composes
//! with the central `Cpu` loop without widening saved state.
//!
//! # Behaviour and quirks
//!
//! 1. `ABCD`, `SBCD`, `PACK` and `UNPK` have register (`opcode & 8 == 0`)
//!    and pre-decrement memory (`opcode & 8 != 0`) forms, with source
//!    register in bits 2..=0 and destination register in bits 11..=9.
//!    Pre-decrement accesses the source first, then the destination.
//!    Byte pre-decrements on `A7` step by two (`ea::step_bytes`); word
//!    pre-decrements always step by two. (Official \[2], pp. 4-2,
//!    4-156, 4-170 and 4-195.)
//! 2. `ABCD` and `SBCD` operate on bytes; register mode replaces only
//!    the low byte of the destination data register. `NBCD` operates on
//!    a data-alterable byte operand. All three update `CCR` via
//!    [`crate::kernel::bcd`]. (Official \[2], pp. 4-2, 4-141 and 4-170.)
//! 3. `PACK` reads a 16-bit source, adds the 16-bit adjustment, and
//!    writes the packed 8-bit destination. `UNPK` reads an 8-bit source,
//!    expands its nibbles into two bytes, adds the 16-bit adjustment, and
//!    writes the 16-bit destination. Register mode leaves the upper bits
//!    of the destination register intact. Neither instruction modifies
//!    `CCR`. (Official \[2], pp. 4-156 to 4-157 and 4-195 to 4-196.)
//!
//! # Known unknowns
//!
//! See `U-4908` for instruction timing against the chip bus and `U-4974`
//! for decimal instruction clock counts, memory `PACK`/`UNPK` bus-cycle
//! breakdown, and undefined `N`/`V` flags.
//!
//! # References
//!
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).

use crate::decode::Mnemonic;
use crate::ea::{self, Effective, Size};
use crate::kernel::bcd;
use crate::state::Registers;

/// Error returned when an executor receives an unexpected mnemonic,
/// missing adjustment word or invalid operand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BcdExecError {
    /// The mnemonic does not belong to this group.
    WrongMnemonic,
    /// `PACK` or `UNPK` was missing its 16-bit adjustment word.
    MissingAdjustment,
    /// The target effective address is not valid for `NBCD`.
    InvalidTarget,
}

fn read_word<F: FnMut(u32, Option<u8>) -> u8>(address: u32, access: &mut F) -> u16 {
    let hi = access(address, None);
    let lo = access(address.wrapping_add(1), None);
    u16::from_be_bytes([hi, lo])
}

fn write_word<F: FnMut(u32, Option<u8>) -> u8>(address: u32, value: u16, access: &mut F) {
    let [hi, lo] = value.to_be_bytes();
    let _ = access(address, Some(hi));
    let _ = access(address.wrapping_add(1), Some(lo));
}

pub(crate) fn predec(registers: &mut Registers, reg: usize, size: Size) -> u32 {
    let step = ea::step_bytes(u8::try_from(reg).unwrap_or(0), size);
    let addr = registers.a[reg].wrapping_sub(step);
    registers.a[reg] = addr;
    addr
}

fn replace_low_byte(reg: u32, byte: u8) -> u32 {
    (reg & 0xFFFF_FF00) | u32::from(byte)
}

fn replace_low_word(reg: u32, word: u16) -> u32 {
    (reg & 0xFFFF_0000) | u32::from(word)
}

/// Executes `ABCD`, `SBCD`, `NBCD`, `PACK` or `UNPK`.
///
/// `target` is only used by `NBCD`; the other four instructions encode
/// their source and destination operands inside `opcode`. `adjustment`
/// must be `Some(word)` for `PACK` and `UNPK` and is ignored otherwise.
///
/// # Errors
///
/// Returns [`BcdExecError`] when `mnemonic` is not a decimal
/// instruction, `PACK`/`UNPK` lacks `adjustment`, or `NBCD` receives a
/// non-data-alterable `target`.
pub fn execute_bcd<F>(
    mnemonic: Mnemonic,
    opcode: u16,
    adjustment: Option<u16>,
    target: Effective,
    registers: &mut Registers,
    mut access: F,
) -> Result<(), BcdExecError>
where
    F: FnMut(u32, Option<u8>) -> u8,
{
    let src_reg = usize::from(opcode & 7);
    let dst_reg = usize::from((opcode >> 9) & 7);
    let memory = opcode & 0x0008 != 0;
    let ccr = registers.sr & 0x001F;
    match mnemonic {
        Mnemonic::Abcd | Mnemonic::Sbcd => {
            let op = if mnemonic == Mnemonic::Abcd {
                bcd::abcd
            } else {
                bcd::sbcd
            };
            if memory {
                let src_addr = predec(registers, src_reg, Size::Byte);
                let src = access(src_addr, None);
                let dst_addr = predec(registers, dst_reg, Size::Byte);
                let dst = access(dst_addr, None);
                let (result, new_ccr) = op(src, dst, ccr);
                let _ = access(dst_addr, Some(result));
                registers.set_ccr(new_ccr);
            } else {
                let [.., src] = registers.d[src_reg].to_be_bytes();
                let [.., dst] = registers.d[dst_reg].to_be_bytes();
                let (result, new_ccr) = op(src, dst, ccr);
                registers.d[dst_reg] = replace_low_byte(registers.d[dst_reg], result);
                registers.set_ccr(new_ccr);
            }
            Ok(())
        }
        Mnemonic::Nbcd => match target {
            Effective::DataRegister(reg) => {
                let idx = usize::from(reg);
                let [.., dst] = registers.d[idx].to_be_bytes();
                let (result, new_ccr) = bcd::nbcd(dst, ccr);
                registers.d[idx] = replace_low_byte(registers.d[idx], result);
                registers.set_ccr(new_ccr);
                Ok(())
            }
            Effective::Memory(addr) => {
                let dst = access(addr, None);
                let (result, new_ccr) = bcd::nbcd(dst, ccr);
                let _ = access(addr, Some(result));
                registers.set_ccr(new_ccr);
                Ok(())
            }
            Effective::AddressRegister(_) | Effective::Immediate(_) => {
                Err(BcdExecError::InvalidTarget)
            }
        },
        Mnemonic::Pack => {
            let adjust = adjustment.ok_or(BcdExecError::MissingAdjustment)?;
            if memory {
                let src_addr = predec(registers, src_reg, Size::Word);
                let src = read_word(src_addr, &mut access);
                let dst_addr = predec(registers, dst_reg, Size::Byte);
                let _ = access(dst_addr, Some(bcd::pack(src, adjust)));
            } else {
                let [_, _, hi, lo] = registers.d[src_reg].to_be_bytes();
                let src = u16::from_be_bytes([hi, lo]);
                registers.d[dst_reg] =
                    replace_low_byte(registers.d[dst_reg], bcd::pack(src, adjust));
            }
            Ok(())
        }
        Mnemonic::Unpk => {
            let adjust = adjustment.ok_or(BcdExecError::MissingAdjustment)?;
            if memory {
                let src_addr = predec(registers, src_reg, Size::Byte);
                let src = access(src_addr, None);
                let dst_addr = predec(registers, dst_reg, Size::Word);
                write_word(dst_addr, bcd::unpack(src, adjust), &mut access);
            } else {
                let [.., src] = registers.d[src_reg].to_be_bytes();
                registers.d[dst_reg] =
                    replace_low_word(registers.d[dst_reg], bcd::unpack(src, adjust));
            }
            Ok(())
        }
        _ => Err(BcdExecError::WrongMnemonic),
    }
}

#[cfg(test)]
mod tests;

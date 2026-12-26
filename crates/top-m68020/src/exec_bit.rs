// SPDX-License-Identifier: MPL-2.0
//! Execution of single-bit (`BTST`, `BCHG`, `BCLR`, `BSET`) and bit-field
//! (`BFTST`, `BFEXTU`, `BFCHG`, `BFEXTS`, `BFCLR`, `BFFFO`, `BFSET`,
//! `BFINS`) instructions for the MC68EC020.
//!
//! This module sits beside the central `Cpu` loop so instruction groups
//! compose without widening the saved state of `Cpu`. Each entry point
//! takes the decoded instruction, the already-resolved [`Effective`]
//! operand and the processor [`Registers`], and accesses memory bytes
//! through a single callback: `access(address, None)` reads a byte and
//! `access(address, Some(value))` writes a byte (its return value is
//! ignored on writes).
//!
//! # Behaviour and quirks
//!
//! 1. Single-bit instructions number bits from the least significant bit
//!    (modulo 32 on `Dn`, modulo 8 on memory or immediate bytes) and
//!    update only `Z`. Dynamic forms (`opcode & 0x0100 != 0`) take the
//!    bit number from `D[(opcode >> 9) & 7]`; static forms take the low
//!    byte of the extension word. (Official \[2], pp. 4-25, 4-27, 4-31
//!    and 4-62.)
//! 2. Bit-field instructions number bits from the most significant bit.
//!    On `Dn`, the offset wraps modulo 32 when selecting the field;
//!    `BFFFO` returns the original unmasked 32-bit offset plus the
//!    first-one index (or width if the field is zero). On memory, the
//!    offset is signed and split by floor division by eight into a byte
//!    displacement from the effective address and a starting bit in
//!    `0..=7`. Fields have width 1 to 32 (encoded width 0 means 32) and
//!    span 1 to 5 consecutive bytes. (Official \[2], pp. 4-33 to 4-52;
//!    single source \[3] for the original `BFFFO` register offset.)
//! 3. `BFCHG`, `BFCLR` and `BFSET` set `N`/`Z` from the field value
//!    before modification; `BFINS` sets `N`/`Z` from the inserted bits.
//!    All eight bit-field instructions clear `V` and `C` and leave `X`
//!    unchanged. (Official \[2], pp. 4-33 to 4-52.)
//! 4. Inserting a field that covers complete bytes needs no destination
//!    read. Partial bytes must keep their other bits. (Official \[1],
//!    section 8.2.14.)
//!
//! # Known unknowns
//!
//! See `U-4908` for instruction timing against the chip bus.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*
//!   (M68020UM/AD Rev. 2).
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).
//! - \[3] `WinUAE`, `gencpu.cpp` at
//!   `07491870b61a20a4b6febf977dacbc2bec25437e`, lines 9137–9147 and
//!   9171–9174.

use crate::decode::Mnemonic;
use crate::ea::Effective;
use crate::kernel::bit::{self, BitOp};
use crate::kernel::bitfield;
use crate::second::{BitField, FieldValue};
use crate::state::Registers;

/// Error returned when an executor receives an unexpected mnemonic or
/// an operand category that the instruction does not allow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BitExecError {
    /// The mnemonic does not belong to this group.
    WrongMnemonic,
    /// The resolved effective address is not valid for the instruction.
    InvalidTarget,
    /// A static (immediate) bit instruction was missing its extension word.
    MissingBitNumber,
}

/// Converts a single-bit [`Mnemonic`] to its [`BitOp`].
#[must_use]
pub const fn bit_op(mnemonic: Mnemonic) -> Option<BitOp> {
    match mnemonic {
        Mnemonic::Btst => Some(BitOp::Test),
        Mnemonic::Bchg => Some(BitOp::Change),
        Mnemonic::Bclr => Some(BitOp::Clear),
        Mnemonic::Bset => Some(BitOp::Set),
        _ => None,
    }
}

/// Executes `BTST`, `BCHG`, `BCLR` or `BSET`.
///
/// `static_bit` must be `Some(word)` when the instruction is the static
/// form (`opcode & 0x0100 == 0`); for dynamic forms (`opcode & 0x0100 != 0`)
/// it is ignored and the bit number comes from `D[(opcode >> 9) & 7]`.
/// Only `BTST` accepts [`Effective::Immediate`], using its low byte.
/// Memory writes happen only for `BCHG`, `BCLR` and `BSET`.
///
/// # Errors
///
/// Returns [`BitExecError`] when `mnemonic` is not a single-bit
/// instruction, a static form lacks `static_bit`, or `target` is not
/// valid for the instruction.
pub fn execute_bit<F>(
    mnemonic: Mnemonic,
    opcode: u16,
    static_bit: Option<u16>,
    target: Effective,
    registers: &mut Registers,
    mut access: F,
) -> Result<(), BitExecError>
where
    F: FnMut(u32, Option<u8>) -> u8,
{
    let op = bit_op(mnemonic).ok_or(BitExecError::WrongMnemonic)?;
    let bit_number = if opcode & 0x0100 != 0 {
        let reg = usize::from((opcode >> 9) & 7);
        registers.d[reg]
    } else {
        let word = static_bit.ok_or(BitExecError::MissingBitNumber)?;
        u32::from(word & 0x00FF)
    };
    let ccr = registers.sr & 0x001F;
    match target {
        Effective::DataRegister(reg) => {
            let idx = usize::from(reg);
            let (updated, new_ccr) = bit::apply_register(op, registers.d[idx], bit_number, ccr);
            registers.d[idx] = updated;
            registers.set_ccr(new_ccr);
            Ok(())
        }
        Effective::Memory(address) => {
            let byte = access(address, None);
            let (updated, new_ccr) = bit::apply_memory(op, byte, bit_number, ccr);
            registers.set_ccr(new_ccr);
            if op != BitOp::Test {
                let _ = access(address, Some(updated));
            }
            Ok(())
        }
        Effective::Immediate(value) if op == BitOp::Test && opcode & 0x0100 != 0 => {
            let [.., low] = value.to_be_bytes();
            let (_, new_ccr) = bit::apply_memory(op, low, bit_number, ccr);
            registers.set_ccr(new_ccr);
            Ok(())
        }
        Effective::AddressRegister(_) | Effective::Immediate(_) => Err(BitExecError::InvalidTarget),
    }
}

/// Evaluates the offset and width operands of a [`BitField`] extension
/// word. Width is returned in `1..=32` (with register width `0` mapped
/// to `32`).
#[must_use]
pub const fn resolve_field_spec(field: BitField, registers: &Registers) -> (u32, u8) {
    let offset = match field.offset {
        FieldValue::Immediate(imm) => imm as u32,
        FieldValue::Register(reg) => registers.d[(reg & 7) as usize],
    };
    let width = match field.width {
        FieldValue::Immediate(imm) => {
            if imm == 0 {
                32
            } else {
                imm
            }
        }
        FieldValue::Register(reg) => {
            let [.., low] = registers.d[(reg & 7) as usize].to_be_bytes();
            let masked = low & 31;
            if masked == 0 { 32 } else { masked }
        }
    };
    (offset, width)
}

/// Byte length (`1..=5`) spanned by a memory bit field starting at
/// bit `start_bit` (`0..=7`) with width `width` (`1..=32`).
#[must_use]
pub const fn memory_span_bytes(start_bit: u8, width: u8) -> usize {
    let eff_width = (width.wrapping_sub(1) & 31) + 1;
    let total = (start_bit & 7) + eff_width;
    total.div_ceil(8) as usize
}

/// Consecutive bytes touched by a memory field, in address order.
#[derive(Clone, Copy)]
pub(crate) struct MemoryField {
    pub(crate) address: u32,
    pub(crate) span: usize,
    start_bit: u8,
    width: u8,
    offset: u32,
    register: usize,
}

impl MemoryField {
    pub(crate) fn whole_bytes(self) -> bool {
        self.start_bit == 0 && self.width.trailing_zeros() >= 3
    }

    pub(crate) fn new(base: u32, field: BitField, registers: &Registers) -> Self {
        let (offset, width) = resolve_field_spec(field, registers);
        let (displacement, start_bit) =
            bitfield::memory_offset(i32::from_be_bytes(offset.to_be_bytes()));
        Self {
            address: base.wrapping_add_signed(displacement),
            span: memory_span_bytes(start_bit, width),
            start_bit,
            width,
            offset,
            register: usize::from(field.register & 7),
        }
    }

    /// Run once, after all input bytes have arrived. A read-only
    /// operation has no replacement bytes.
    pub(crate) fn apply(
        self,
        mnemonic: Mnemonic,
        bytes: [u8; 5],
        registers: &mut Registers,
    ) -> Result<Option<[u8; 5]>, BitExecError> {
        let bytes = &bytes[..self.span];
        let extracted = bitfield::memory_field(bytes, self.start_bit, self.width)
            .ok_or(BitExecError::InvalidTarget)?;
        let (write_back, ccr) = apply_field_op(
            mnemonic,
            extracted,
            self.offset,
            self.width,
            self.register,
            registers,
        )?;
        registers.set_ccr(ccr);
        write_back
            .map(|value| {
                bitfield::replace_memory_field(bytes, self.start_bit, self.width, value)
                    .ok_or(BitExecError::InvalidTarget)
            })
            .transpose()
    }
}

fn apply_field_op(
    mnemonic: Mnemonic,
    extracted: u32,
    offset: u32,
    width: u8,
    src_reg: usize,
    registers: &mut Registers,
) -> Result<(Option<u32>, u16), BitExecError> {
    let ccr = registers.sr & 0x001F;
    Ok(match mnemonic {
        Mnemonic::Bftst => (None, bitfield::test(extracted, width, ccr)),
        Mnemonic::Bfextu => {
            let (value, new_ccr) = bitfield::extract(extracted, width, false, ccr);
            registers.d[src_reg] = value;
            (None, new_ccr)
        }
        Mnemonic::Bfexts => {
            let (value, new_ccr) = bitfield::extract(extracted, width, true, ccr);
            registers.d[src_reg] = value;
            (None, new_ccr)
        }
        Mnemonic::Bfchg => {
            let (value, new_ccr) = bitfield::change(extracted, width, ccr);
            (Some(value), new_ccr)
        }
        Mnemonic::Bfclr => {
            let (value, new_ccr) = bitfield::clear(extracted, width, ccr);
            (Some(value), new_ccr)
        }
        Mnemonic::Bfset => {
            let (value, new_ccr) = bitfield::set(extracted, width, ccr);
            (Some(value), new_ccr)
        }
        Mnemonic::Bfffo => {
            let (value, new_ccr) = bitfield::find_first_one(extracted, offset, width, ccr);
            registers.d[src_reg] = value;
            (None, new_ccr)
        }
        Mnemonic::Bfins => {
            let (value, new_ccr) = bitfield::insert(extracted, registers.d[src_reg], width, ccr);
            (Some(value), new_ccr)
        }
        _ => return Err(BitExecError::WrongMnemonic),
    })
}

/// Executes any of the eight bit-field instructions (`BFTST`, `BFEXTU`,
/// `BFCHG`, `BFEXTS`, `BFCLR`, `BFFFO`, `BFSET`, `BFINS`).
///
/// For [`Effective::Memory`], the signed 32-bit offset is split with
/// [`bitfield::memory_offset`], the base address is adjusted with
/// wrapping arithmetic, and the field spans 1 to 5 consecutive bytes.
/// Whole-byte `BFINS` skips the read. Only `BFCHG`, `BFCLR`, `BFSET` and
/// `BFINS` write back.
///
/// # Errors
///
/// Returns [`BitExecError`] when `mnemonic` is not a bit-field
/// instruction, or `target` is not `Dn` or memory (or is memory for a
/// read-modify-write field error).
pub fn execute_bitfield<F>(
    mnemonic: Mnemonic,
    field: BitField,
    target: Effective,
    registers: &mut Registers,
    mut access: F,
) -> Result<(), BitExecError>
where
    F: FnMut(u32, Option<u8>) -> u8,
{
    match target {
        Effective::DataRegister(reg) => {
            let (offset, width) = resolve_field_spec(field, registers);
            let data_reg = usize::from(field.register & 7);
            let target_reg = usize::from(reg);
            let extracted = bitfield::register_field(registers.d[target_reg], offset, width);
            let (write_back, new_ccr) =
                apply_field_op(mnemonic, extracted, offset, width, data_reg, registers)?;
            if let Some(value) = write_back {
                registers.d[target_reg] =
                    bitfield::replace_register_field(registers.d[target_reg], offset, width, value);
            }
            registers.set_ccr(new_ccr);
            Ok(())
        }
        Effective::Memory(base) => {
            let window = MemoryField::new(base, field, registers);
            let mut bytes = [0u8; 5];
            if mnemonic != Mnemonic::Bfins || !window.whole_bytes() {
                for (idx, slot) in bytes.iter_mut().take(window.span).enumerate() {
                    let delta = u32::try_from(idx).unwrap_or(0);
                    *slot = access(window.address.wrapping_add(delta), None);
                }
            }
            if let Some(replaced) = window.apply(mnemonic, bytes, registers)? {
                for (idx, &byte) in replaced.iter().take(window.span).enumerate() {
                    let delta = u32::try_from(idx).unwrap_or(0);
                    let _ = access(window.address.wrapping_add(delta), Some(byte));
                }
            }
            Ok(())
        }
        Effective::AddressRegister(_) | Effective::Immediate(_) => Err(BitExecError::InvalidTarget),
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: MPL-2.0
//! Execution of program-control instructions (`BRA`, `BSR`, `Bcc`,
//! `DBcc`, `Scc`, `JMP`, `JSR`, `RTS`, `RTR`, `RTD`, `LINK`, `LINK.L`,
//! `UNLK`) for the MC68EC020.
//!
//! # Behaviour and quirks
//!
//! 1. `BRA`, `BSR` and `Bcc` share the displacement encoding in bits
//!    7..=0: a nonzero byte other than `$FF` is a signed 8-bit
//!    displacement; `$00` selects a signed 16-bit extension word; `$FF`
//!    selects a signed 32-bit extension long word (new on the 68020).
//!    In all three sizes the displacement is added to `instruction_pc + 2`.
//!    `BSR` pushes the address of the following instruction (`+2`, `+4`,
//!    or `+6`). (Official \[2], pp. 4-22, 4-58 and 4-60.)
//! 2. `DBcc` evaluates its condition first; when true it falls through
//!    without touching `Dn`. When false it decrements only the low 16
//!    bits of `Dn` and branches to `instruction_pc + 2 + sign_ext(d16)`
//!    unless the new low word is `$FFFF`. (Official \[2], p. 4-89.)
//! 3. `Scc` writes `$FF` (condition true) or `$00` (condition false) to
//!    a byte operand without affecting `CCR`; on `Dn`, only bits 7..=0
//!    change. (Official \[2], p. 4-172.)
//! 4. `RTD` pops the 32-bit return address first and then adds the
//!    sign-extended 16-bit displacement to `A7`. `RTR` pops a word into
//!    `CCR` (bits 4..=0 only) before popping `PC`. (Official \[2],
//!    pp. 4-166 and 4-168.)
//! 5. `LINK.W` / `LINK.L` push the original value of `An` to `A7 - 4`,
//!    copy `A7 - 4` into `An`, and then add the displacement to `A7`.
//!    For `LINK A7, #d`, the original `A7` is saved and `A7` becomes
//!    `(A7_orig - 4) + d`. `UNLK` loads `A7` from `An`, reads the saved
//!    `An` from `(A7)+`, and writes it to `An` (so `UNLK A7` replaces
//!    `A7` with the popped value). (Official \[2], pp. 4-109 and 4-194.)
//! 6. A taken control transfer to an odd target address returns
//!    [`ControlOutcome::AddressError`] instead of loading an odd `PC`.
//!    Because the 68020 detects an odd instruction address on the target
//!    prefetch, stack side effects (`BSR`/`JSR` return-address push,
//!    `RTS`/`RTR`/`RTD` pops and `RTD` adjustment, `RTR` `CCR` load)
//!    complete before the fault is reported. A not-taken branch never
//!    raises an address error even if its displacement is odd.
//!    (Official \[1], section 6.1.3.)
//!
//! # Known unknowns
//!
//! - `U-4975`: program-control instruction timing, pipeline-refill overlap,
//!   and MC68EC020 silicon verification of the value pushed by `LINK A7`.
//! - Odd-`A7` data-stack bus faults belong to C-17.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*
//!   (M68020UM/AD Rev. 2).
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).

use crate::cond;
use crate::decode::Mnemonic;
use crate::ea::Effective;
use crate::state::Registers;

/// Displacement of `BRA`, `BSR` or `Bcc`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchDisplacement {
    /// 8-bit displacement embedded in bits 7..=0 (`1..=127` or `-128..=-2`).
    Byte(i8),
    /// 16-bit extension word (`opcode & 0x00FF == 0x00`).
    Word(i16),
    /// 32-bit extension long word (`opcode & 0x00FF == 0xFF`).
    Long(i32),
}

impl BranchDisplacement {
    /// Sign-extended byte offset from `instruction_pc + 2`.
    #[must_use]
    pub const fn offset(self) -> u32 {
        let signed = match self {
            Self::Byte(d) => d as i32,
            Self::Word(d) => d as i32,
            Self::Long(d) => d,
        };
        u32::from_be_bytes(signed.to_be_bytes())
    }

    /// Length of the branch instruction in bytes (2, 4 or 6).
    #[must_use]
    pub const fn instruction_len(self) -> u32 {
        match self {
            Self::Byte(_) => 2,
            Self::Word(_) => 4,
            Self::Long(_) => 6,
        }
    }
}

/// Result of executing a program-control instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlOutcome {
    /// Instruction completed normally; `registers.pc` holds the next PC.
    Ok,
    /// A taken branch, jump, call or return targeted an odd address.
    AddressError {
        /// The odd target address.
        target: u32,
        /// Address of the faulting instruction.
        instruction_address: u32,
    },
}

/// Error returned when an executor receives an unexpected mnemonic or
/// invalid operand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlExecError {
    /// The mnemonic does not belong to this group.
    WrongMnemonic,
    /// Missing extension displacement word(s).
    MissingDisplacement,
    /// Invalid target effective address for the instruction.
    InvalidTarget,
}

fn read_word<F: FnMut(u32, Option<u8>) -> u8>(address: u32, access: &mut F) -> u16 {
    let hi = access(address, None);
    let lo = access(address.wrapping_add(1), None);
    u16::from_be_bytes([hi, lo])
}

fn read_long<F: FnMut(u32, Option<u8>) -> u8>(address: u32, access: &mut F) -> u32 {
    let b0 = access(address, None);
    let b1 = access(address.wrapping_add(1), None);
    let b2 = access(address.wrapping_add(2), None);
    let b3 = access(address.wrapping_add(3), None);
    u32::from_be_bytes([b0, b1, b2, b3])
}

fn write_long<F: FnMut(u32, Option<u8>) -> u8>(address: u32, value: u32, access: &mut F) {
    let bytes = value.to_be_bytes();
    for (idx, &byte) in bytes.iter().enumerate() {
        let delta = u32::try_from(idx).unwrap_or(0);
        let _ = access(address.wrapping_add(delta), Some(byte));
    }
}

fn push_long<F: FnMut(u32, Option<u8>) -> u8>(
    registers: &mut Registers,
    value: u32,
    access: &mut F,
) {
    let sp = registers.a[7].wrapping_sub(4);
    registers.a[7] = sp;
    write_long(sp, value, access);
}

fn pop_long<F: FnMut(u32, Option<u8>) -> u8>(registers: &mut Registers, access: &mut F) -> u32 {
    let sp = registers.a[7];
    let value = read_long(sp, access);
    registers.a[7] = sp.wrapping_add(4);
    value
}

fn pop_word<F: FnMut(u32, Option<u8>) -> u8>(registers: &mut Registers, access: &mut F) -> u16 {
    let sp = registers.a[7];
    let value = read_word(sp, access);
    registers.a[7] = sp.wrapping_add(2);
    value
}

pub(crate) fn set_pc_checked(registers: &mut Registers, target: u32, op_pc: u32) -> ControlOutcome {
    if target & 1 != 0 {
        ControlOutcome::AddressError {
            target,
            instruction_address: op_pc,
        }
    } else {
        registers.pc = target;
        ControlOutcome::Ok
    }
}

/// Decodes the displacement size of `BRA`, `BSR` or `Bcc` from `opcode`
/// and optional extension words `(word1, word2)`.
///
/// # Errors
///
/// Returns [`ControlExecError::MissingDisplacement`] when the opcode
/// requires a 16-bit or 32-bit extension that was not supplied.
pub const fn decode_branch_displacement(
    opcode: u16,
    ext_word: Option<u16>,
    ext_low: Option<u16>,
) -> Result<BranchDisplacement, ControlExecError> {
    let [_, low] = opcode.to_be_bytes();
    match low {
        0x00 => match ext_word {
            Some(word) => Ok(BranchDisplacement::Word(i16::from_be_bytes(
                word.to_be_bytes(),
            ))),
            None => Err(ControlExecError::MissingDisplacement),
        },
        0xFF => match (ext_word, ext_low) {
            (Some(hi), Some(lo)) => {
                let raw = ((hi as u32) << 16) | (lo as u32);
                Ok(BranchDisplacement::Long(i32::from_be_bytes(
                    raw.to_be_bytes(),
                )))
            }
            _ => Err(ControlExecError::MissingDisplacement),
        },
        byte => Ok(BranchDisplacement::Byte(i8::from_be_bytes([byte]))),
    }
}

/// Keep a taken branch distinguishable from fall-through even when
/// both lead to the same address. Only the former refills the pipe.
pub(crate) fn branch_target(
    mnemonic: Mnemonic,
    opcode: u16,
    op_pc: u32,
    displacement: BranchDisplacement,
    sr: u16,
) -> Result<Option<u32>, ControlExecError> {
    let take = match mnemonic {
        Mnemonic::Bra | Mnemonic::Bsr => true,
        Mnemonic::Bcc => cond::test((opcode >> 8) & 0xF, sr),
        _ => return Err(ControlExecError::WrongMnemonic),
    };
    Ok(take.then_some(op_pc.wrapping_add(2).wrapping_add(displacement.offset())))
}

/// Executes `BRA`, `BSR` or `Bcc`.
///
/// # Errors
///
/// Returns [`ControlExecError::WrongMnemonic`] if `mnemonic` is not one
/// of `Bra`, `Bsr` or `Bcc`.
pub fn execute_branch<F: FnMut(u32, Option<u8>) -> u8>(
    mnemonic: Mnemonic,
    opcode: u16,
    op_pc: u32,
    displacement: BranchDisplacement,
    registers: &mut Registers,
    mut access: F,
) -> Result<ControlOutcome, ControlExecError> {
    let next_pc = op_pc.wrapping_add(displacement.instruction_len());
    let Some(target) = branch_target(mnemonic, opcode, op_pc, displacement, registers.sr)? else {
        registers.pc = next_pc;
        return Ok(ControlOutcome::Ok);
    };
    if mnemonic == Mnemonic::Bsr {
        push_long(registers, next_pc, &mut access);
    }
    Ok(set_pc_checked(registers, target, op_pc))
}

/// Executes `DBcc Dn, <disp16>`.
#[must_use]
pub fn execute_dbcc(
    opcode: u16,
    op_pc: u32,
    disp16: i16,
    registers: &mut Registers,
) -> ControlOutcome {
    if let Some(target) = dbcc_target(opcode, op_pc, disp16, registers) {
        set_pc_checked(registers, target, op_pc)
    } else {
        registers.pc = op_pc.wrapping_add(4);
        ControlOutcome::Ok
    }
}

pub(crate) fn dbcc_target(
    opcode: u16,
    op_pc: u32,
    disp16: i16,
    registers: &mut Registers,
) -> Option<u32> {
    if cond::test((opcode >> 8) & 0xF, registers.sr) {
        return None;
    }
    let reg = usize::from(opcode & 7);
    let [_, _, hi, lo] = registers.d[reg].to_be_bytes();
    let count = u16::from_be_bytes([hi, lo]).wrapping_sub(1);
    registers.d[reg] = (registers.d[reg] & 0xFFFF_0000) | u32::from(count);
    (count != 0xFFFF).then_some(op_pc.wrapping_add(2).wrapping_add_signed(i32::from(disp16)))
}

/// Executes `Scc <ea>` and advances `registers.pc` to `next_pc`.
///
/// # Errors
///
/// Returns [`ControlExecError::InvalidTarget`] when `target` is not a
/// data register or memory address.
pub fn execute_scc<W: FnMut(u32, u8)>(
    opcode: u16,
    next_pc: u32,
    target: Effective,
    registers: &mut Registers,
    mut write_byte: W,
) -> Result<(), ControlExecError> {
    let ccr = registers.sr & 0x001F;
    let byte = if cond::test((opcode >> 8) & 0xF, ccr) {
        0xFF
    } else {
        0x00
    };
    match target {
        Effective::DataRegister(reg) => {
            let idx = usize::from(reg);
            registers.d[idx] = (registers.d[idx] & 0xFFFF_FF00) | u32::from(byte);
            registers.pc = next_pc;
            Ok(())
        }
        Effective::Memory(addr) => {
            write_byte(addr, byte);
            registers.pc = next_pc;
            Ok(())
        }
        Effective::AddressRegister(_) | Effective::Immediate(_) => {
            Err(ControlExecError::InvalidTarget)
        }
    }
}

/// Instruction position and optional displacement for [`execute_control`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControlContext {
    /// Address of the instruction's first word.
    pub op_pc: u32,
    /// Address of the instruction immediately following this one.
    pub next_pc: u32,
    /// Sign-extended displacement for `RTD`, `LINK` or `LINK.L`.
    pub displacement: Option<i32>,
}

/// Compute the stack transfer and the two register writes of `LINK`.
/// Sample the source before updating either register, including for A7.
pub(crate) fn link_frame(registers: &mut Registers, opcode: u16, disp: i32) -> (u32, u32) {
    let reg = usize::from(opcode & 7);
    let pushed = registers.a[reg];
    let new_sp = registers.a[7].wrapping_sub(4);
    registers.a[reg] = new_sp;
    registers.a[7] = new_sp.wrapping_add_signed(disp);
    (new_sp, pushed)
}

pub(crate) fn unlink_frame(registers: &mut Registers, opcode: u16, saved: u32) {
    let reg = usize::from(opcode & 7);
    registers.a[7] = registers.a[reg].wrapping_add(4);
    registers.a[reg] = saved;
}

/// Executes `JMP`, `JSR`, `RTS`, `RTR`, `RTD`, `LINK`, `LINK.L` or `UNLK`.
///
/// # Errors
///
/// Returns [`ControlExecError`] when `mnemonic` is not one of these
/// instructions, `context.displacement` is missing for
/// `RTD`/`LINK`/`LINK.L`, or `JMP`/`JSR` receives a non-memory target.
pub fn execute_control<F>(
    mnemonic: Mnemonic,
    opcode: u16,
    context: ControlContext,
    target: Effective,
    registers: &mut Registers,
    mut access: F,
) -> Result<ControlOutcome, ControlExecError>
where
    F: FnMut(u32, Option<u8>) -> u8,
{
    let op_pc = context.op_pc;
    let next_pc = context.next_pc;
    let displacement = context.displacement;
    match mnemonic {
        Mnemonic::Jmp => {
            let Effective::Memory(addr) = target else {
                return Err(ControlExecError::InvalidTarget);
            };
            Ok(set_pc_checked(registers, addr, op_pc))
        }
        Mnemonic::Jsr => {
            let Effective::Memory(addr) = target else {
                return Err(ControlExecError::InvalidTarget);
            };
            push_long(registers, next_pc, &mut access);
            Ok(set_pc_checked(registers, addr, op_pc))
        }
        Mnemonic::Rts => {
            let addr = pop_long(registers, &mut access);
            Ok(set_pc_checked(registers, addr, op_pc))
        }
        Mnemonic::Rtr => {
            let ccr = pop_word(registers, &mut access);
            registers.set_ccr(ccr);
            let addr = pop_long(registers, &mut access);
            Ok(set_pc_checked(registers, addr, op_pc))
        }
        Mnemonic::Rtd => {
            let disp = displacement.ok_or(ControlExecError::MissingDisplacement)?;
            let addr = pop_long(registers, &mut access);
            registers.a[7] = registers.a[7].wrapping_add_signed(disp);
            Ok(set_pc_checked(registers, addr, op_pc))
        }
        Mnemonic::Link | Mnemonic::LinkLong => {
            let disp = displacement.ok_or(ControlExecError::MissingDisplacement)?;
            let (new_sp, pushed) = link_frame(registers, opcode, disp);
            write_long(new_sp, pushed, &mut access);
            registers.pc = next_pc;
            Ok(ControlOutcome::Ok)
        }
        Mnemonic::Unlk => {
            let reg = usize::from(opcode & 7);
            let frame_sp = registers.a[reg];
            let saved = read_long(frame_sp, &mut access);
            unlink_frame(registers, opcode, saved);
            registers.pc = next_pc;
            Ok(ControlOutcome::Ok)
        }
        _ => Err(ControlExecError::WrongMnemonic),
    }
}

#[cfg(test)]
mod tests;

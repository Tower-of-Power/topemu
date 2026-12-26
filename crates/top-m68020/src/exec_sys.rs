// SPDX-License-Identifier: MPL-2.0
//! Execution of system-control instructions (`MOVEC`, `MOVES`, `MOVE`
//! to/from `SR`/`CCR`/`USP`, `ORI`/`ANDI`/`EORI` to `CCR`/`SR`, `STOP`,
//! `RESET`, `TRAP`, `TRAPcc`, `TRAPV`, `BKPT`) for the MC68EC020.
//!
//! # Behaviour and quirks
//!
//! 1. Privileged instructions raise `Vector::PRIVILEGE` (vector 8,
//!    format `$0`, stacked PC = instruction address) when `SR.S == 0`:
//!    `MOVEC`, `MOVES`, `MOVE from SR` (privileged from 68010 onward),
//!    `MOVE to SR`, `MOVE USP`, `ORI/ANDI/EORI to SR`, `STOP` and
//!    `RESET`. (Official \[2], section 6.)
//! 2. `MOVEC` checks privilege **before** checking whether the 12-bit
//!    control-register code is valid; an unknown code in supervisor mode
//!    raises `Vector::ILLEGAL` (vector 4, format `$0`). `SFC` and `DFC`
//!    keep bits 2..=0; `CACR` keeps only `E` and `F` while write-only
//!    bits `CE` and `C` clear one entry (at `CAAR`) or the whole cache
//!    and read back as zero. `MSP` and `ISP` alias `A7` whenever they
//!    are the active stack (`Stack::selected(sr)`). (Official \[1],
//!    section 4; \[2], pp. 6-22 to 6-23.)
//! 3. `MOVES` transfers through `SFC` (memory to register) or `DFC`
//!    (register to memory) and returns the function code for the bus
//!    unit. Loading a byte or word into `An` sign-extends to 32 bits.
//!    When a store also updates its source address register via the
//!    EA, the 68020 stores the updated value. (Official \[2], pp. 6-24
//!    to 6-26, including the implementation note.)
//! 4. `STOP #imm16` writes `imm16 & SR_MASK` through
//!    [`Registers::set_sr`] (switching `A7` if `S` or `M` changed) and
//!    sets `registers.stopped = true`. `RESET` leaves registers
//!    unchanged and signals a 512-clock external reset pulse. (Official
//!    \[1] §5.8, p. 5-77 and \[2], pp. 6-83 and 6-85.)
//! 5. `TRAP #n` raises vector `32 + n` with format `$0`. `TRAPV` and
//!    `TRAPcc` raise vector 7 with format `$2` when their condition
//!    holds. `BKPT #n` has no external breakpoint hardware on the CD32
//!    and raises `Vector::ILLEGAL` (vector 4, format `$0`).
//!    (Official \[1] §§5.4.2, 6.1.4–6.1.6 and table 6-5,
//!    and \[2], pp. 4-53, 4-188 to 4-191.)
//!
//! # Known unknowns
//!
//! `U-4965` covers reserved bits of a `MOVES` extension.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*
//!   (M68020UM/AD Rev. 2).
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).

use crate::cond;
use crate::decode::Mnemonic;
use crate::ea::{Effective, Size};
use crate::exception::{Frame, Vector};
use crate::second::{AlternateMove, ControlMove, GeneralRegister};
use crate::state::{
    CACR_C, CACR_CE, CACR_E, CACR_F, CCR_V, Cache, ControlRegister, Registers, Stack,
};

/// Outcome of executing a system-control instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemOutcome {
    /// Instruction completed normally.
    Ok,
    /// Instruction issued a `MOVES` transfer with the given function code.
    Moves {
        /// 3-bit function code (`SFC` or `DFC`).
        function_code: u8,
    },
    /// `STOP` entered the dormant state until an interrupt or reset.
    Stopped,
    /// `RESET` requests asserting the external reset line.
    ResetPulse,
    /// Instruction raised an exception.
    Exception {
        /// Vector number to take.
        vector: Vector,
        /// Stack frame format to push.
        frame: Frame,
    },
}

/// Error returned when an executor receives an invalid operand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemExecError {
    /// Mnemonic does not belong to this helper.
    WrongMnemonic,
    /// Missing extension word required by the instruction.
    MissingExtension,
    /// Target effective address is invalid for the instruction.
    InvalidTarget,
}

const fn privilege_violation() -> SystemOutcome {
    SystemOutcome::Exception {
        vector: Vector::PRIVILEGE,
        frame: Frame::Short,
    }
}

const fn illegal_instruction() -> SystemOutcome {
    SystemOutcome::Exception {
        vector: Vector::ILLEGAL,
        frame: Frame::Short,
    }
}

fn write_general(registers: &mut Registers, reg: GeneralRegister, value: u32) {
    let idx = usize::from(reg.number & 7);
    if reg.address {
        registers.a[idx] = value;
    } else {
        registers.d[idx] = value;
    }
}

fn read_control(registers: &Registers, control: ControlRegister) -> u32 {
    let active = Stack::selected(registers.sr);
    match control {
        ControlRegister::Sfc => u32::from(registers.sfc & 7),
        ControlRegister::Dfc => u32::from(registers.dfc & 7),
        ControlRegister::Cacr => u32::from(registers.cacr & (CACR_E | CACR_F)),
        ControlRegister::Usp => {
            if active == Stack::User {
                registers.a[7]
            } else {
                registers.usp
            }
        }
        ControlRegister::Vbr => registers.vbr,
        ControlRegister::Caar => registers.caar,
        ControlRegister::Msp => {
            if active == Stack::Master {
                registers.a[7]
            } else {
                registers.msp
            }
        }
        ControlRegister::Isp => {
            if active == Stack::Interrupt {
                registers.a[7]
            } else {
                registers.isp
            }
        }
    }
}

fn write_control(
    registers: &mut Registers,
    cache: &mut Cache,
    control: ControlRegister,
    value: u32,
) {
    let active = Stack::selected(registers.sr);
    match control {
        ControlRegister::Sfc => {
            let [.., low] = value.to_be_bytes();
            registers.sfc = low & 7;
        }
        ControlRegister::Dfc => {
            let [.., low] = value.to_be_bytes();
            registers.dfc = low & 7;
        }
        ControlRegister::Cacr => {
            let [.., low] = value.to_be_bytes();
            if low & CACR_C != 0 {
                *cache = Cache::empty();
            } else if low & CACR_CE != 0 {
                cache.clear_entry(registers.caar);
            }
            registers.cacr = low & (CACR_E | CACR_F);
        }
        ControlRegister::Usp => {
            if active == Stack::User {
                registers.a[7] = value;
            } else {
                registers.usp = value;
            }
        }
        ControlRegister::Vbr => registers.vbr = value,
        ControlRegister::Caar => registers.caar = value,
        ControlRegister::Msp => {
            if active == Stack::Master {
                registers.a[7] = value;
            } else {
                registers.msp = value;
            }
        }
        ControlRegister::Isp => {
            if active == Stack::Interrupt {
                registers.a[7] = value;
            } else {
                registers.isp = value;
            }
        }
    }
}

/// Executes `MOVEC` (`opcode & 1 == 0`: control to general; `1`: general
/// to control).
#[must_use]
pub fn execute_movec(
    opcode: u16,
    ext_word: u16,
    registers: &mut Registers,
    cache: &mut Cache,
) -> SystemOutcome {
    if !registers.supervisor() {
        return privilege_violation();
    }
    let Some(spec) = ControlMove::from_word(ext_word) else {
        return illegal_instruction();
    };
    if opcode & 1 == 0 {
        let value = read_control(registers, spec.control);
        write_general(registers, spec.register, value);
    } else {
        let value = registers.read_general(spec.register);
        write_control(registers, cache, spec.control, value);
    }
    SystemOutcome::Ok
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

fn sign_extend(value: u32, size: Size) -> u32 {
    let sign = size.sign_bit();
    if value & sign != 0 {
        value | !size.mask()
    } else {
        value & size.mask()
    }
}

/// Executes `MOVES` using `SFC` (read) or `DFC` (write).
///
/// # Errors
///
/// Returns [`SystemExecError::InvalidTarget`] when `target` is not
/// memory.
pub fn execute_moves<F>(
    size: Size,
    spec: AlternateMove,
    target: Effective,
    registers: &mut Registers,
    mut access: F,
) -> Result<SystemOutcome, SystemExecError>
where
    F: FnMut(u32, Option<u8>) -> u8,
{
    if !registers.supervisor() {
        return Ok(privilege_violation());
    }
    let Effective::Memory(addr) = target else {
        return Err(SystemExecError::InvalidTarget);
    };
    if spec.to_memory {
        let value = registers.read_general(spec.register);
        write_sized(addr, size, value, &mut access);
        Ok(SystemOutcome::Moves {
            function_code: registers.dfc & 7,
        })
    } else {
        let raw = read_sized(addr, size, &mut access);
        load_moves(size, spec.register, raw, registers);
        Ok(SystemOutcome::Moves {
            function_code: registers.sfc & 7,
        })
    }
}

/// Complete a MOVES load after the last byte has arrived.
pub(crate) fn load_moves(size: Size, reg: GeneralRegister, raw: u32, registers: &mut Registers) {
    let idx = usize::from(reg.number & 7);
    if reg.address {
        registers.a[idx] = sign_extend(raw, size);
    } else {
        let mask = size.mask();
        registers.d[idx] = (registers.d[idx] & !mask) | (raw & mask);
    }
}

/// Executes status-register moves and immediate operations:
/// `MOVE from SR`, `MOVE to SR`, `MOVE from CCR`, `MOVE to CCR`,
/// `MOVE USP`, `ORI/ANDI/EORI to CCR`, `ORI/ANDI/EORI to SR`.
///
/// # Errors
///
/// Returns [`SystemExecError`] when `mnemonic` does not belong here,
/// `immediate` is missing for immediate ops, or `target` is invalid.
pub fn execute_status_op(
    mnemonic: Mnemonic,
    opcode: u16,
    immediate: Option<u16>,
    target: Effective,
    registers: &mut Registers,
) -> Result<(SystemOutcome, Option<u16>), SystemExecError> {
    match mnemonic {
        Mnemonic::MoveFromSr => {
            if !registers.supervisor() {
                return Ok((privilege_violation(), None));
            }
            match target {
                Effective::DataRegister(reg) => {
                    let idx = usize::from(reg);
                    registers.d[idx] = (registers.d[idx] & 0xFFFF_0000) | u32::from(registers.sr);
                }
                Effective::Memory(_) => {}
                Effective::AddressRegister(_) | Effective::Immediate(_) => {
                    return Err(SystemExecError::InvalidTarget);
                }
            }
            Ok((SystemOutcome::Ok, Some(registers.sr)))
        }
        Mnemonic::MoveToSr => {
            if !registers.supervisor() {
                return Ok((privilege_violation(), None));
            }
            let value = immediate.ok_or(SystemExecError::MissingExtension)?;
            registers.set_sr(value);
            Ok((SystemOutcome::Ok, None))
        }
        Mnemonic::MoveFromCcr => {
            let ccr = registers.sr & 0x001F;
            match target {
                Effective::DataRegister(reg) => {
                    let idx = usize::from(reg);
                    registers.d[idx] = (registers.d[idx] & 0xFFFF_0000) | u32::from(ccr);
                }
                Effective::Memory(_) => {}
                Effective::AddressRegister(_) | Effective::Immediate(_) => {
                    return Err(SystemExecError::InvalidTarget);
                }
            }
            Ok((SystemOutcome::Ok, Some(ccr)))
        }
        Mnemonic::MoveToCcr => {
            let value = immediate.ok_or(SystemExecError::MissingExtension)?;
            registers.set_ccr(value);
            Ok((SystemOutcome::Ok, None))
        }
        Mnemonic::MoveUsp => {
            if !registers.supervisor() {
                return Ok((privilege_violation(), None));
            }
            let reg = usize::from(opcode & 7);
            if opcode & 0x0008 == 0 {
                registers.usp = registers.a[reg];
            } else {
                registers.a[reg] = registers.usp;
            }
            Ok((SystemOutcome::Ok, None))
        }
        Mnemonic::OriToCcr | Mnemonic::AndiToCcr | Mnemonic::EoriToCcr => {
            let imm = immediate.ok_or(SystemExecError::MissingExtension)?;
            let next = match mnemonic {
                Mnemonic::OriToCcr => registers.sr | imm,
                Mnemonic::AndiToCcr => (registers.sr & 0xFF00) | (registers.sr & imm & 0x00FF),
                _ => registers.sr ^ (imm & 0x00FF),
            };
            registers.set_ccr(next);
            Ok((SystemOutcome::Ok, None))
        }
        Mnemonic::OriToSr | Mnemonic::AndiToSr | Mnemonic::EoriToSr => {
            if !registers.supervisor() {
                return Ok((privilege_violation(), None));
            }
            let imm = immediate.ok_or(SystemExecError::MissingExtension)?;
            let next = match mnemonic {
                Mnemonic::OriToSr => registers.sr | imm,
                Mnemonic::AndiToSr => registers.sr & imm,
                _ => registers.sr ^ imm,
            };
            registers.set_sr(next);
            Ok((SystemOutcome::Ok, None))
        }
        _ => Err(SystemExecError::WrongMnemonic),
    }
}

/// Executes `STOP`, `RESET`, `TRAP`, `TRAPcc`, `TRAPV` and `BKPT`.
///
/// # Errors
///
/// Returns [`SystemExecError`] when `mnemonic` is not one of these or
/// `STOP` lacks its immediate word.
pub fn execute_system_trap(
    mnemonic: Mnemonic,
    opcode: u16,
    immediate: Option<u16>,
    registers: &mut Registers,
) -> Result<SystemOutcome, SystemExecError> {
    match mnemonic {
        Mnemonic::Stop => {
            if !registers.supervisor() {
                return Ok(privilege_violation());
            }
            let value = immediate.ok_or(SystemExecError::MissingExtension)?;
            registers.set_sr(value);
            registers.stopped = true;
            Ok(SystemOutcome::Stopped)
        }
        Mnemonic::Reset => {
            if !registers.supervisor() {
                return Ok(privilege_violation());
            }
            Ok(SystemOutcome::ResetPulse)
        }
        Mnemonic::Trap => {
            let [_, low] = opcode.to_be_bytes();
            Ok(SystemOutcome::Exception {
                vector: Vector::trap(low & 0x0F),
                frame: Frame::Short,
            })
        }
        Mnemonic::Trapv => {
            if registers.sr & CCR_V != 0 {
                Ok(SystemOutcome::Exception {
                    vector: Vector::TRAPCC,
                    frame: Frame::InstructionAddress,
                })
            } else {
                Ok(SystemOutcome::Ok)
            }
        }
        Mnemonic::Trapcc => {
            let ccr = registers.sr & 0x001F;
            if cond::test((opcode >> 8) & 0xF, ccr) {
                Ok(SystemOutcome::Exception {
                    vector: Vector::TRAPCC,
                    frame: Frame::InstructionAddress,
                })
            } else {
                Ok(SystemOutcome::Ok)
            }
        }
        Mnemonic::Bkpt => Ok(illegal_instruction()),
        _ => Err(SystemExecError::WrongMnemonic),
    }
}

#[cfg(test)]
mod tests;

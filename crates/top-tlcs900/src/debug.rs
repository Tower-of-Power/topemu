// SPDX-License-Identifier: MPL-2.0
//! Debugger register pokes and prefetch maintenance (`docs/debug-mutation.md` §4.3).
//!
//! The engine keeps decode results (operand address, branch target, condition) and
//! in-flight bus beats that were derived from the registers, so a register change is
//! legal only where no instruction work is outstanding. [`Cpu::debug_quiescent`] names
//! that state. Everything here is deliberately small: it changes only the register
//! file and the prefetch queue, never a latch or a bus beat.

use super::{Cpu, Kind, Position, Registers};

/// A register a debugger may poke.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugRegister {
    /// The address of the next code byte.
    Pc,
    /// The status register. Fixed bits are forced as a guest write would.
    Sr,
    /// The alternate flag byte.
    FAlt,
    /// The register-file pointer, SR bits 9:8.
    Rfp,
    /// General register `reg` (0..=3 is XWA, XBC, XDE, XHL) of bank `bank` (0..=3).
    Bank { bank: u8, reg: u8 },
    /// 0..=3 is XIX, XIY, XIZ, XSP.
    Index(u8),
}

/// Why a poke was refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugPokeError {
    /// Instruction work is outstanding, so a register cannot change without a stale latch.
    Unavailable,
    /// A value outside the register's width or a register that does not exist.
    InvalidTarget,
}

impl DebugRegister {
    /// The value a poke of `value` leaves, after range checking and the fixed bits a
    /// guest write would force.
    ///
    /// # Errors
    /// `InvalidTarget` for a value wider than the register or an out-of-range selector.
    pub const fn masked(self, value: u32) -> Result<u32, DebugPokeError> {
        match self {
            Self::Pc if value <= 0xff_ffff => Ok(value),
            Self::Sr if value <= 0xffff => Ok((value & 0x73d7) | 0x8800),
            Self::FAlt if value <= 0xff => Ok(value & 0xd7),
            Self::Rfp if value <= 3 => Ok(value),
            Self::Bank { bank, reg } if bank < 4 && reg < 4 => Ok(value),
            Self::Index(index) if index < 4 => Ok(value),
            _ => Err(DebugPokeError::InvalidTarget),
        }
    }
}

fn read(regs: &Registers, reg: DebugRegister) -> u32 {
    match reg {
        DebugRegister::Pc => regs.pc & 0xff_ffff,
        DebugRegister::Sr => regs.sr.into(),
        DebugRegister::FAlt => regs.f_alt.into(),
        DebugRegister::Rfp => regs.bank().into(),
        DebugRegister::Bank { bank, reg } => {
            regs.banks[usize::from(bank & 3)][usize::from(reg & 3)]
        }
        DebugRegister::Index(index) => regs.index[usize::from(index & 3)],
    }
}

impl Cpu {
    /// Whether registers may change. The CPU must stand between instructions with
    /// nothing in flight: no bus beat, no pending transfer, an empty decode, no
    /// accepted or selected interrupt, and either running or held at a HALT gate.
    #[must_use]
    pub fn debug_quiescent(&self) -> bool {
        let s = &self.0;
        let idle = s.decode.len == 0
            && !s.decode.executing
            && s.decode.entry == 0
            && s.decode.step == 0
            && !s.decode.applied;
        s.cycle.position == Position::Ready
            && s.transfer.len == 0
            && idle
            && s.accepted.level == 0
            && s.selected.level == 0
            && matches!(
                s.boundary,
                super::Boundary::Running | super::Boundary::Gated
            )
            && !(s.halted && s.boundary == super::Boundary::Running)
    }

    /// The projected value of one register.
    #[must_use]
    pub fn debug_register(&self, reg: DebugRegister) -> u32 {
        read(&self.0.regs, reg)
    }

    /// Change one register to a value already passed through [`DebugRegister::masked`].
    ///
    /// A PC change empties the prefetch queue exactly as a taken jump does, so the next
    /// fetch demand-fills from the new address and no memory is read here.
    ///
    /// # Errors
    /// `Unavailable` unless [`Cpu::debug_quiescent`]; `InvalidTarget` for an unmasked value.
    pub fn debug_poke(&mut self, reg: DebugRegister, value: u32) -> Result<(), DebugPokeError> {
        if !self.debug_quiescent() {
            return Err(DebugPokeError::Unavailable);
        }
        if reg.masked(value)? != value {
            return Err(DebugPokeError::InvalidTarget);
        }
        let s = &mut self.0;
        match reg {
            DebugRegister::Pc => {
                s.regs.pc = value;
                s.queue = [0; 4];
                s.count = 0;
                s.unknown = 0;
                s.decode.start = value;
            }
            DebugRegister::Sr => s.regs.sr = value as u16,
            DebugRegister::FAlt => s.regs.f_alt = value as u8,
            DebugRegister::Rfp => s.regs.sr = (s.regs.sr & !0x0300) | ((value as u16) << 8),
            DebugRegister::Bank { bank, reg } => {
                s.regs.banks[usize::from(bank)][usize::from(reg)] = value;
            }
            DebugRegister::Index(index) => s.regs.index[usize::from(index)] = value,
        }
        Ok(())
    }

    /// The bytes the prefetch queue holds: the address of the head and how many.
    #[must_use]
    pub fn debug_queue(&self) -> (u32, u8) {
        (self.0.regs.pc & 0xff_ffff, self.0.count)
    }

    /// Whether an instruction fetch is in flight, which holds bytes the poke cannot reach.
    #[must_use]
    pub fn debug_fetch_in_flight(&self) -> bool {
        let s = &self.0;
        let beat = s.cycle.position != Position::Ready
            && matches!(s.cycle.req.kind, Kind::Demand | Kind::Refill);
        let burst = s.transfer.len != 0 && matches!(s.transfer.kind, Kind::Demand | Kind::Refill);
        beat || burst
    }

    /// Replace one queued code byte when `address` lies inside the queue.
    /// Returns whether a byte was replaced.
    pub fn debug_patch_queue(&mut self, address: u32, value: u8) -> bool {
        let s = &mut self.0;
        let offset = address.wrapping_sub(s.regs.pc) & 0xff_ffff;
        match s.queue.get_mut(offset as usize) {
            Some(slot) if offset < u32::from(s.count) => {
                *slot = value;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boundary() -> Cpu {
        Cpu::queued(Registers::COLD, &[0x00, 0x00, 0x00, 0x00]).unwrap()
    }

    #[test]
    fn a_fresh_boundary_is_quiescent_and_a_started_decode_is_not() {
        let cpu = boundary();
        assert!(cpu.debug_quiescent());
        let mut started = boundary();
        started.0.decode.len = 1;
        assert!(!started.debug_quiescent());
        let mut pending = boundary();
        pending.0.accepted.level = 3;
        assert!(!pending.debug_quiescent());
    }

    #[test]
    fn masks_follow_the_guest_write_rules() {
        assert_eq!(DebugRegister::Sr.masked(0), Ok(0x8800));
        assert_eq!(DebugRegister::Sr.masked(0xffff), Ok(0xfbd7));
        assert_eq!(DebugRegister::FAlt.masked(0xff), Ok(0xd7));
        assert_eq!(
            DebugRegister::Pc.masked(0x100_0000),
            Err(DebugPokeError::InvalidTarget)
        );
        assert_eq!(
            DebugRegister::Rfp.masked(4),
            Err(DebugPokeError::InvalidTarget)
        );
        assert_eq!(
            DebugRegister::Bank { bank: 4, reg: 0 }.masked(0),
            Err(DebugPokeError::InvalidTarget)
        );
        assert_eq!(DebugRegister::Index(3).masked(u32::MAX), Ok(u32::MAX));
    }

    #[test]
    fn pokes_change_only_the_named_field() {
        let mut cpu = boundary();
        let before = *cpu.registers();
        cpu.debug_poke(DebugRegister::Bank { bank: 2, reg: 1 }, 0x1234_5678)
            .unwrap();
        cpu.debug_poke(DebugRegister::Rfp, 3).unwrap();
        let after = *cpu.registers();
        assert_eq!(after.banks[2][1], 0x1234_5678);
        assert_eq!(after.bank(), 3);
        assert_eq!(after.sr & !0x0300, before.sr & !0x0300);
        assert_eq!(after.index, before.index);
        assert_eq!(after.pc, before.pc);
    }

    #[test]
    fn a_pc_poke_flushes_the_queue_and_restarts_decode_at_the_target() {
        let mut cpu = boundary();
        assert_eq!(cpu.debug_queue().1, 4);
        cpu.debug_poke(DebugRegister::Pc, 0x4000).unwrap();
        assert_eq!(cpu.debug_queue(), (0x4000, 0));
        assert_eq!(cpu.instruction_address(), 0x4000);
        assert_eq!(cpu.registers().pc, 0x4000);
    }

    #[test]
    fn refusals_change_nothing() {
        let mut cpu = boundary();
        cpu.0.decode.len = 1;
        let before = cpu;
        assert_eq!(
            cpu.debug_poke(DebugRegister::Pc, 0x4000),
            Err(DebugPokeError::Unavailable)
        );
        assert_eq!(cpu, before);
        let mut cpu = boundary();
        let before = cpu;
        assert_eq!(
            cpu.debug_poke(DebugRegister::Sr, 0),
            Err(DebugPokeError::InvalidTarget)
        );
        assert_eq!(cpu, before);
    }

    #[test]
    fn queue_patches_reach_only_queued_bytes() {
        let mut cpu = Cpu::queued(
            Registers {
                pc: 0x4000,
                ..Registers::COLD
            },
            &[1, 2, 3],
        )
        .unwrap();
        assert!(cpu.debug_patch_queue(0x4001, 9));
        assert!(!cpu.debug_patch_queue(0x4003, 9));
        assert!(!cpu.debug_patch_queue(0x3fff, 9));
        assert_eq!(cpu.0.queue, [1, 9, 3, 0]);
        assert!(!cpu.debug_fetch_in_flight());
    }
}

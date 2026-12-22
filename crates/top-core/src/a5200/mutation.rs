// SPDX-License-Identifier: MPL-2.0
//! Canonical DRAM and SALLY register edits (debug mutation contract §§2–4).
//!
//! A debugger edit targets physical storage and does not issue bus strobes.
//! The CPU has no prefetch queue. Architectural register edits use the
//! shared 6502 instruction boundary and status mask.

use alloc::vec::Vec;
use top_6502::DebugPokeError;
pub use top_6502::DebugRegister;

use super::A5200;
use crate::System;

/// Rejection before a debugger edit changes the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MutationError {
    Provisional,
    InvalidTarget,
    Unavailable,
}

impl From<DebugPokeError> for MutationError {
    fn from(error: DebugPokeError) -> Self {
        match error {
            DebugPokeError::InvalidTarget => Self::InvalidTarget,
            DebugPokeError::Unavailable => Self::Unavailable,
        }
    }
}

impl System<A5200> {
    /// Immutable physical cartridge image in payload order.
    #[must_use]
    pub fn a5200_rom(&self) -> &[u8] {
        self.machine.sys.cart.rom()
    }

    /// Immutable physical BIOS image without its logical mirror.
    #[must_use]
    pub fn a5200_bios(&self) -> &[u8] {
        &self.machine.sys.bios
    }

    #[must_use]
    pub const fn a5200_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    #[must_use]
    pub fn a5200_debug_canonical(&self) -> bool {
        self.machine.canonical().is_ok()
    }

    /// Apply sorted, disjoint, physical DRAM edits through the page barrier.
    ///
    /// # Errors
    /// Refuses a provisional cut, overlapping or unsorted ranges, and
    /// ranges that would extend outside DRAM. Nothing is written on refusal.
    pub fn a5200_debug_write(
        &mut self,
        writes: &[(usize, Vec<u8>)],
    ) -> Result<bool, MutationError> {
        if !self.a5200_debug_canonical() {
            return Err(MutationError::Provisional);
        }
        let ram = self.a5200_dram();
        let mut previous_end = 0;
        for (start, bytes) in writes {
            if *start < previous_end {
                return Err(MutationError::InvalidTarget);
            }
            previous_end = start
                .checked_add(bytes.len())
                .filter(|&end| end <= ram.len())
                .ok_or(MutationError::InvalidTarget)?;
        }
        let mut changed = false;
        let ram = &mut self.machine.sys.dram;
        for (start, bytes) in writes {
            if ram.bytes()[*start..*start + bytes.len()] != bytes[..] {
                let stored = ram.write(*start, bytes);
                debug_assert!(stored);
                changed = true;
            }
        }
        if changed {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changed)
    }

    #[must_use]
    pub fn a5200_debug_register(&self, register: DebugRegister) -> u16 {
        self.machine.sys.cpu.debug_register(register)
    }

    /// Poke architectural registers, with the last value winning for duplicate names.
    ///
    /// # Errors
    /// Refuses a provisional cut, an active instruction, or an out-of-range value.
    /// No register is applied until every value has been validated.
    pub fn a5200_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<(DebugRegister, u16, u16)>, MutationError> {
        if !self.a5200_debug_canonical() {
            return Err(MutationError::Provisional);
        }
        let cpu = &mut self.machine.sys.cpu;
        if !cpu.debug_between_instructions() {
            return Err(MutationError::Unavailable);
        }
        let mut plan = Vec::new();
        for &(register, value) in pokes {
            let after = register.masked(value)?;
            if let Some((_, _, existing)) = plan.iter_mut().find(|(id, _, _)| *id == register) {
                *existing = after;
            } else {
                plan.push((register, cpu.debug_register(register), after));
            }
        }
        plan.retain(|(_, before, after)| before != after);
        for &(register, _, after) in &plan {
            cpu.debug_poke(register, u32::from(after))?;
        }
        if !plan.is_empty() {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(plan)
    }
}

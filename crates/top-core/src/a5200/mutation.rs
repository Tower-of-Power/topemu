// SPDX-License-Identifier: MPL-2.0
//! Canonical DRAM and SALLY register edits (debug mutation contract §§2–4).
//!
//! A debugger edit targets physical storage and does not issue bus strobes.
//! The CPU has no prefetch queue. Architectural register edits use the
//! shared 6502 instruction boundary and status mask.

use alloc::vec::Vec;
use top_6502::DebugPokeError;
pub use top_6502::DebugRegister;

use super::{A5200, owner::KEY};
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

/// Write `writes` as one edit. See `A5200DebugExt::a5200_debug_write`.
pub(super) fn write_dram(
    system: &mut System<A5200>,
    writes: &[(usize, Vec<u8>)],
) -> Result<bool, MutationError> {
    system.access(&KEY).edit_with(
        |_| MutationError::Provisional,
        |machine| {
            let ram = &mut machine.dram;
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
            for (start, bytes) in writes {
                if ram.bytes()[*start..*start + bytes.len()] != bytes[..] {
                    let stored = ram.write(*start, bytes);
                    debug_assert!(stored);
                    changed = true;
                }
            }
            Ok((changed, changed))
        },
    )
}

/// Poke `pokes` as one edit. See `A5200DebugExt::a5200_debug_poke`.
pub(super) fn poke(
    system: &mut System<A5200>,
    pokes: &[(DebugRegister, u32)],
) -> Result<Vec<(DebugRegister, u16, u16)>, MutationError> {
    system.access(&KEY).edit_with(
        |_| MutationError::Provisional,
        |machine| {
            let cpu = &mut machine.cpu;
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
            let changed = !plan.is_empty();
            Ok((plan, changed))
        },
    )
}

// SPDX-License-Identifier: MPL-2.0
//! Atomic physical RAM and idle Sally register writes for debugger clients.

use alloc::vec::Vec;
pub use top_6502::{DebugPokeError, DebugRegister};

use super::{A7800, BusMaster, CpuWait, System, decode::Decode};
use top_time::A7800Timebase as Clock;

/// A writable physical storage view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800Memory {
    /// The console SRAM, including CPU mirrors.
    BaseRam,
    /// The RIOT's 128 bytes of internal RAM.
    RiotRam,
    /// The fitted cartridge RAM, in physical order.
    CartRam,
    /// The fitted High Score Cartridge's working SRAM.
    HscSram,
}

/// One submitted byte range.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A7800MemoryWrite {
    pub space: A7800Memory,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted batch, with the stored before and after images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A7800MemoryChange {
    pub space: A7800Memory,
    pub offset: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// One changed register, after masking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800RegisterChange {
    pub register: DebugRegister,
    pub before: u16,
    pub after: u16,
}

/// Why a mutation was refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800MutationError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// The target is outside the writable views, overlaps another write of the batch or
    /// does not fit its register.
    InvalidTarget,
    /// The Sally is inside an instruction, an interrupt or reset sequence, or jammed.
    Unavailable,
}

impl From<DebugPokeError> for A7800MutationError {
    fn from(error: DebugPokeError) -> Self {
        match error {
            DebugPokeError::Unavailable => Self::Unavailable,
            DebugPokeError::InvalidTarget => Self::InvalidTarget,
        }
    }
}

impl System<A7800> {
    /// The count of admitted debugger mutations and loads, for stale-history checks.
    #[must_use]
    pub const fn a7800_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// One writable view, read directly from storage.
    #[must_use]
    pub fn a7800_memory(&self, space: A7800Memory) -> Option<&[u8]> {
        let bus = &self.machine.sys.bus;
        match space {
            A7800Memory::BaseRam => Some(bus.ram.bytes()),
            A7800Memory::RiotRam => Some(bus.riot.ram.bytes()),
            A7800Memory::CartRam => bus.cart_memory().map(top_state::MemBlock::bytes),
            A7800Memory::HscSram => self.a7800_hsc_sram(),
        }
    }

    /// Write byte ranges directly to physical storage.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `InvalidTarget` for a range outside its view
    /// or two writes of one batch that touch the same byte. Nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a range validated above is inconsistent with its storage block.
    pub fn a7800_debug_write(
        &mut self,
        writes: &[A7800MemoryWrite],
    ) -> Result<Vec<A7800MemoryChange>, A7800MutationError> {
        if self.machine.canonical().is_err() {
            return Err(A7800MutationError::Provisional);
        }
        let mut touched: Vec<(u8, u64, u64)> = Vec::new();
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            let storage = self
                .a7800_memory(write.space)
                .ok_or(A7800MutationError::Unavailable)?;
            let end = write
                .offset
                .checked_add(write.bytes.len() as u64)
                .filter(|&end| end <= storage.len() as u64)
                .ok_or(A7800MutationError::InvalidTarget)?;
            let view = write.space as u8;
            if touched
                .iter()
                .any(|&(v, a, b)| v == view && write.offset < b && a < end)
            {
                return Err(A7800MutationError::InvalidTarget);
            }
            touched.push((view, write.offset, end));
        }
        let mut changes = Vec::new();
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            // Validated above: the range lies inside the view.
            let start = usize::try_from(write.offset).expect("validated offset");
            let current = &self.a7800_memory(write.space).expect("validated space")
                [start..start + write.bytes.len()];
            if current == write.bytes.as_slice() {
                continue;
            }
            changes.push(A7800MemoryChange {
                space: write.space,
                offset: write.offset,
                before: current.to_vec(),
                after: write.bytes.clone(),
            });
        }
        if changes.is_empty() {
            return Ok(changes);
        }
        let bus = &mut self.machine.sys.bus;
        for change in &changes {
            let start = usize::try_from(change.offset).expect("validated offset");
            let stored = match change.space {
                A7800Memory::BaseRam => &mut bus.ram,
                A7800Memory::RiotRam => &mut bus.riot.ram,
                A7800Memory::CartRam => bus.cart_memory_mut().expect("validated cartridge RAM"),
                A7800Memory::HscSram => &mut bus.hsc.as_mut().expect("validated HSC").sram,
            };
            assert!(
                stored.write(start, &change.after),
                "a validated range lies inside its storage block"
            );
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(changes)
    }

    /// The projected value of one Sally register.
    #[must_use]
    pub fn a7800_debug_register(&self, register: DebugRegister) -> u16 {
        self.machine.sys.cpu.debug_register(register)
    }

    /// Whether registers may change at this cut.
    #[must_use]
    pub fn a7800_debug_quiescent(&self) -> bool {
        self.machine.canonical().is_ok()
            && self
                .machine
                .sys
                .board
                .slot
                .is_none_or(|slot| slot.captured.is_none())
            && self.machine.sys.cpu.debug_between_instructions()
    }

    /// Poke Sally registers. A register named twice takes its last value.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `Unavailable` unless the Sally stands between
    /// two instructions or a granted replacement fetch would require a different
    /// slot period, `InvalidTarget` for a value wider than its register. Nothing is
    /// applied on error.
    ///
    /// # Panics
    /// Panics if a validated register write fails at an idle CPU boundary.
    pub fn a7800_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<A7800RegisterChange>, A7800MutationError> {
        if self.machine.canonical().is_err() {
            return Err(A7800MutationError::Provisional);
        }
        let cpu = &self.machine.sys.cpu;
        if !self.a7800_debug_quiescent() {
            return Err(A7800MutationError::Unavailable);
        }
        let mut plan: Vec<(DebugRegister, u16)> = Vec::with_capacity(pokes.len());
        for &(register, value) in pokes {
            let value = register.masked(value)?;
            match plan.iter_mut().find(|(r, _)| *r == register) {
                Some(entry) => entry.1 = value,
                None => plan.push((register, value)),
            }
        }
        let mut changes = Vec::new();
        for &(register, value) in &plan {
            let before = cpu.debug_register(register);
            // An unchanged register is no change.
            if value != before {
                changes.push(A7800RegisterChange {
                    register,
                    before,
                    after: value,
                });
            }
        }
        // The fetch proposal is regenerated from PC. A granted slot can keep
        // its original timing only when the replacement decode has that period.
        let replacement = if let Some(slot) = self.machine.sys.board.slot
            && let Some(pc) = changes
                .iter()
                .find(|change| change.register == DebugRegister::Pc)
        {
            let decode = Decode::new(slot.control, pc.after, BusMaster::Sally, true);
            let period = if slot.wait == Some(CpuWait::Halt) {
                Clock::CPU_FAST
            } else {
                decode.period(slot.control)
            };
            if period != slot.end - slot.grant {
                return Err(A7800MutationError::Unavailable);
            }
            Some(decode)
        } else {
            None
        };
        let cpu = &mut self.machine.sys.cpu;
        for change in &changes {
            cpu.debug_poke(change.register, u32::from(change.after))
                .expect("validated register at an idle Sally boundary");
        }
        if let Some(decode) = replacement
            && let Some(slot) = &mut self.machine.sys.board.slot
        {
            slot.decode = decode;
        }
        if !changes.is_empty() {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }
}

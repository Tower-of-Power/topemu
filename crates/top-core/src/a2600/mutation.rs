// SPDX-License-Identifier: MPL-2.0
//! Admitted debugger mutation of the Atari 2600 (`docs/debug-mutation.md` §4.4).
//!
//! Two kinds of change reach the machine between runs: bytes of the 128-byte RIOT RAM and
//! of the cartridge RAM, and 6507 registers between two instructions. Each call validates
//! the whole batch first and applies it second, so a refusal changes nothing. A changing
//! call bumps the debug epoch once. Nothing here is a bus access: no cycle, strobe or
//! cartridge hotspot is produced.
//!
//! The 6507 has no prefetch queue, so a RAM byte that an instruction is about to fetch
//! needs no patch: the fetch reads storage when its cycle strobes. The TIA and RIOT
//! registers, the cartridge ROM and every hotspot are refused. They are ports, and a poke
//! would invent a bus effect.

use alloc::vec::Vec;
pub use top_6502::{DebugPokeError, DebugRegister};

use super::{A2600, System, cart::Cartridge};

/// A writable physical storage view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A2600Memory {
    /// The 128 bytes of RIOT RAM, logical `$0080..=$00FF`.
    Ram,
    /// The cartridge's RAM, in bank order. Absent on a cartridge without RAM.
    CartRam,
}

/// The number of bytes of RIOT RAM.
pub const RAM_LEN: usize = 0x80;

/// One submitted byte range.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A2600MemoryWrite {
    pub space: A2600Memory,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted batch, with the stored before and after images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A2600MemoryChange {
    pub space: A2600Memory,
    pub offset: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// One changed register, after masking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A2600RegisterChange {
    pub register: DebugRegister,
    pub before: u16,
    pub after: u16,
}

/// Why a mutation was refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A2600MutationError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// The target is outside the writable views, overlaps another write of the batch or
    /// does not fit its register.
    InvalidTarget,
    /// The 6507 is inside an instruction, an interrupt or reset sequence, or jammed.
    Unavailable,
}

impl From<DebugPokeError> for A2600MutationError {
    fn from(error: DebugPokeError) -> Self {
        match error {
            DebugPokeError::Unavailable => Self::Unavailable,
            DebugPokeError::InvalidTarget => Self::InvalidTarget,
        }
    }
}

impl System<A2600> {
    /// The count of admitted debugger mutations and loads, for stale-history checks.
    #[must_use]
    pub const fn a2600_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// One writable view, read directly from storage.
    #[must_use]
    pub fn a2600_memory(&self, space: A2600Memory) -> &[u8] {
        match space {
            A2600Memory::Ram => self.machine.sys.riot.ram.bytes(),
            A2600Memory::CartRam => self.machine.sys.cart.ram(),
        }
    }

    /// Write byte ranges into RIOT RAM and cartridge RAM.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `InvalidTarget` for a range outside its view
    /// or two writes of one batch that touch the same byte. Nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a range validated above is inconsistent with its storage block.
    pub fn a2600_debug_write(
        &mut self,
        writes: &[A2600MemoryWrite],
    ) -> Result<Vec<A2600MemoryChange>, A2600MutationError> {
        if self.machine.canonical().is_err() {
            return Err(A2600MutationError::Provisional);
        }
        let mut touched: Vec<(u8, u64, u64)> = Vec::new();
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            let end = write
                .offset
                .checked_add(write.bytes.len() as u64)
                .filter(|&end| end <= self.a2600_memory(write.space).len() as u64)
                .ok_or(A2600MutationError::InvalidTarget)?;
            let view = write.space as u8;
            if touched
                .iter()
                .any(|&(v, a, b)| v == view && write.offset < b && a < end)
            {
                return Err(A2600MutationError::InvalidTarget);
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
            let current = &self.a2600_memory(write.space)[start..start + write.bytes.len()];
            if current == write.bytes.as_slice() {
                continue;
            }
            changes.push(A2600MemoryChange {
                space: write.space,
                offset: write.offset,
                before: current.to_vec(),
                after: write.bytes.clone(),
            });
        }
        if changes.is_empty() {
            return Ok(changes);
        }
        let sys = &mut self.machine.sys;
        for change in &changes {
            let start = usize::try_from(change.offset).expect("validated offset");
            let stored = match change.space {
                A2600Memory::Ram => sys.riot.ram.write(start, &change.after),
                A2600Memory::CartRam => sys.cart.debug_write_ram(start, &change.after),
            };
            assert!(stored, "a validated range lies inside its storage block");
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(changes)
    }

    /// The projected value of one 6507 register.
    #[must_use]
    pub fn a2600_debug_register(&self, register: DebugRegister) -> u16 {
        self.machine.sys.cpu.debug_register(register)
    }

    /// Whether registers may change at this cut.
    #[must_use]
    pub fn a2600_debug_quiescent(&self) -> bool {
        self.machine.canonical().is_ok() && self.machine.sys.cpu.debug_between_instructions()
    }

    /// Poke 6507 registers. A register named twice takes its last value.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `Unavailable` unless the 6507 stands between
    /// two instructions, `InvalidTarget` for a value wider than its register. Nothing is
    /// applied on error.
    pub fn a2600_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<A2600RegisterChange>, A2600MutationError> {
        if self.machine.canonical().is_err() {
            return Err(A2600MutationError::Provisional);
        }
        let cpu = &self.machine.sys.cpu;
        if !cpu.debug_between_instructions() {
            return Err(A2600MutationError::Unavailable);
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
                changes.push(A2600RegisterChange {
                    register,
                    before,
                    after: value,
                });
            }
        }
        let cpu = &mut self.machine.sys.cpu;
        for change in &changes {
            cpu.debug_poke(change.register, u32::from(change.after))?;
        }
        if !changes.is_empty() {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }
}

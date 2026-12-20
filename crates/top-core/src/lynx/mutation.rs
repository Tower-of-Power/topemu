// SPDX-License-Identifier: MPL-2.0
//! Admitted debugger mutation primitives for the Atari Lynx (`#429`,
//! `docs/debug-mutation.md` §§2–4).
//!
//! Two kinds of change reach the machine between runs: physical storage bytes
//! (64 KiB DRAM, Bank-1 NVRAM / `LNX2` persistent RAM, and Microwire `93Cxx`
//! serial EEPROM) through the `MemBlock` write barrier, and 65SC02 registers
//! (`PC`, `A`, `X`, `Y`, `S`, `P`) between instructions. Every call validates
//! the entire batch before mutating anything so a refusal leaves live state
//! untouched, drops no-op components without bumping `debug_epoch`, and bumps
//! `debug_epoch` exactly once per changing batch.
//!
//! Nothing here synthesizes a bus cycle, shifts the `74HC164`/`74HC4040`
//! cartridge counters, pops `SERDAT`, latches Suzy `UNSAFE`, or fabricates
//! durable disk writes.

use alloc::vec::Vec;
pub use top_6502::{DebugPokeError, DebugRegister};

use super::Lynx;
use crate::System;

/// A writable physical storage view on the Atari Lynx.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxMemorySpace {
    /// Physical 64 KiB DRAM (`$0000..=$FFFF`), bypassing `MAPCTL` overlays.
    Dram,
    /// Cartridge Bank-1 NVRAM / `LNX2` persistent RAM in save-file bank order.
    CartNvram,
    /// Serial Microwire `93C46`–`93C86` EEPROM array, when fitted.
    Eeprom,
}

/// One submitted physical byte range in an atomic mutation batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxMemoryWrite {
    pub space: LynxMemorySpace,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted batch with exact before and after images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxMemoryChange {
    pub space: LynxMemorySpace,
    pub offset: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// One changed 65SC02 register, after masking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxRegisterChange {
    pub register: DebugRegister,
    pub before: u16,
    pub after: u16,
}

/// Why a Lynx core mutation was refused. A refusal leaves machine state untouched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxMutationError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// Out-of-range target, overlapping batch ranges, or out-of-range register value.
    InvalidTarget,
    /// Storage is absent (unfitted NVRAM/EEPROM) or the 65SC02 is not between instructions.
    Unavailable,
}

impl From<DebugPokeError> for LynxMutationError {
    fn from(error: DebugPokeError) -> Self {
        match error {
            DebugPokeError::Unavailable => Self::Unavailable,
            DebugPokeError::InvalidTarget => Self::InvalidTarget,
        }
    }
}

impl System<Lynx> {
    /// Monotonic count of admitted mutations and loads, for stale-history checks.
    #[must_use]
    pub const fn lynx_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// Length in bytes of a writable physical space, or `None` when unfitted.
    #[must_use]
    pub fn lynx_writable_memory_len(&self, space: LynxMemorySpace) -> Option<usize> {
        match space {
            LynxMemorySpace::Dram => Some(self.machine.sys.bus.dram.len()),
            LynxMemorySpace::CartNvram => {
                let len = self.machine.sys.bus.cart.nvram_len();
                (len > 0).then_some(len)
            }
            LynxMemorySpace::Eeprom => self.machine.sys.bus.cart.eeprom_bytes().map(<[u8]>::len),
        }
    }

    /// Read a range from a writable physical space without side effects.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Unavailable`] when NVRAM/EEPROM is unfitted, or
    /// [`LynxMutationError::InvalidTarget`] when the range exceeds the space length.
    pub fn lynx_debug_read_memory(
        &self,
        space: LynxMemorySpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, LynxMutationError> {
        let total = self
            .lynx_writable_memory_len(space)
            .ok_or(LynxMutationError::Unavailable)?;
        let start = usize::try_from(offset).map_err(|_| LynxMutationError::InvalidTarget)?;
        let end = start
            .checked_add(len)
            .filter(|&end| end <= total)
            .ok_or(LynxMutationError::InvalidTarget)?;
        match space {
            LynxMemorySpace::Dram => Ok(self.machine.sys.bus.dram.bytes()[start..end].to_vec()),
            LynxMemorySpace::CartNvram => self
                .machine
                .sys
                .bus
                .cart
                .read_nvram_slice(start, len)
                .ok_or(LynxMutationError::InvalidTarget),
            LynxMemorySpace::Eeprom => self
                .machine
                .sys
                .bus
                .cart
                .eeprom_bytes()
                .and_then(|bytes| bytes.get(start..end))
                .map(<[u8]>::to_vec)
                .ok_or(LynxMutationError::Unavailable),
        }
    }

    /// Atomically validate and apply physical memory writes through the `MemBlock`
    /// write barrier. No-op writes are omitted; a batch that changes at least one
    /// byte increments `debug_epoch` once.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Provisional`] at a provisional cut,
    /// [`LynxMutationError::Unavailable`] for absent NVRAM/EEPROM, or
    /// [`LynxMutationError::InvalidTarget`] for out-of-range or overlapping ranges.
    /// Nothing changes on error.
    pub fn lynx_debug_write_memory(
        &mut self,
        writes: &[LynxMemoryWrite],
    ) -> Result<Vec<LynxMemoryChange>, LynxMutationError> {
        if self.machine.canonical().is_err() {
            return Err(LynxMutationError::Provisional);
        }
        let mut touched: Vec<(u8, u64, u64)> = Vec::new();
        for write in writes {
            let total = self
                .lynx_writable_memory_len(write.space)
                .ok_or(LynxMutationError::Unavailable)?;
            if write.bytes.is_empty() {
                continue;
            }
            let total_u64 = u64::try_from(total).map_err(|_| LynxMutationError::InvalidTarget)?;
            let len_u64 =
                u64::try_from(write.bytes.len()).map_err(|_| LynxMutationError::InvalidTarget)?;
            let end = write
                .offset
                .checked_add(len_u64)
                .filter(|&end| end <= total_u64)
                .ok_or(LynxMutationError::InvalidTarget)?;
            let tag = write.space as u8;
            if touched
                .iter()
                .any(|&(v, a, b)| v == tag && write.offset < b && a < end)
            {
                return Err(LynxMutationError::InvalidTarget);
            }
            touched.push((tag, write.offset, end));
        }

        let mut changes = Vec::new();
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            let current =
                self.lynx_debug_read_memory(write.space, write.offset, write.bytes.len())?;
            if current == write.bytes {
                continue;
            }
            changes.push(LynxMemoryChange {
                space: write.space,
                offset: write.offset,
                before: current,
                after: write.bytes.clone(),
            });
        }
        if changes.is_empty() {
            return Ok(changes);
        }

        let bus = &mut self.machine.sys.bus;
        for change in &changes {
            let start =
                usize::try_from(change.offset).map_err(|_| LynxMutationError::InvalidTarget)?;
            let ok = match change.space {
                LynxMemorySpace::Dram => bus.dram.write(start, &change.after),
                LynxMemorySpace::CartNvram => bus.cart.debug_write_nvram(start, &change.after),
                LynxMemorySpace::Eeprom => bus.cart.debug_write_eeprom(start, &change.after),
            };
            if !ok {
                return Err(LynxMutationError::InvalidTarget);
            }
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(changes)
    }

    /// Projected value of one 65SC02 architectural register.
    #[must_use]
    pub fn lynx_debug_register(&self, register: DebugRegister) -> u16 {
        self.machine.sys.cpu.debug_register(register)
    }

    /// True when 65SC02 registers may be poked cleanly at this cut: canonical cut,
    /// CPU awake (not halted by `CPUSLEEP`), standing between instructions, and
    /// no opcode fetch strobe already latched.
    #[must_use]
    pub fn lynx_debug_quiescent(&self) -> bool {
        if self.machine.canonical().is_err() || self.machine.sys.bus.mikey.sleeping() {
            return false;
        }
        if !self.machine.sys.cpu.debug_between_instructions() {
            return false;
        }
        let cut = self.cut().edge;
        !self
            .machine
            .sys
            .cpu
            .in_flight_timing()
            .is_some_and(|timing| timing.effect.is_some_and(|effect| effect < cut))
    }

    /// Atomically validate and apply 65SC02 register pokes. A register named twice
    /// in one batch takes its last value. No-op batches do not bump `debug_epoch`.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Provisional`] at a provisional cut,
    /// [`LynxMutationError::Unavailable`] unless [`Self::lynx_debug_quiescent`], or
    /// [`LynxMutationError::InvalidTarget`] for an out-of-range value. Nothing
    /// changes on error.
    pub fn lynx_debug_poke_registers(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<LynxRegisterChange>, LynxMutationError> {
        if self.machine.canonical().is_err() {
            return Err(LynxMutationError::Provisional);
        }
        if !self.lynx_debug_quiescent() {
            return Err(LynxMutationError::Unavailable);
        }
        let mut plan: Vec<(DebugRegister, u16)> = Vec::with_capacity(pokes.len());
        for &(register, value) in pokes {
            let masked = register.masked(value)?;
            match plan.iter_mut().find(|(existing, _)| *existing == register) {
                Some(entry) => entry.1 = masked,
                None => plan.push((register, masked)),
            }
        }
        let mut changes = Vec::new();
        for &(register, after) in &plan {
            let before = self.machine.sys.cpu.debug_register(register);
            if after != before {
                changes.push(LynxRegisterChange {
                    register,
                    before,
                    after,
                });
            }
        }
        if changes.is_empty() {
            return Ok(changes);
        }
        let mut pc_changed = false;
        for change in &changes {
            self.machine
                .sys
                .cpu
                .debug_poke(change.register, u32::from(change.after))?;
            if change.register == DebugRegister::Pc {
                pc_changed = true;
            }
        }
        if pc_changed {
            self.machine.sys.bus.board.row = None;
            self.machine.sys.bus.board.jmp = false;
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(changes)
    }
}

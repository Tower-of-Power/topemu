// SPDX-License-Identifier: MPL-2.0
//! The board half of the ELF cartridge (issue #425): how [`Mapper`] hands the cycles of the bus to
//! [`crate::cart::elf::Runtime`]. The specification is the header of `cart/elf.rs`.
//!
//! An ELF cartridge rides the dispatch that the ARM boards already use (`arm` is `Some` with
//! `Family::Elf`), so no other mapper pays for it: the bus path of a mapper without an Arm gains no
//! test, and the one byte that the board ORs into every cycle (`Cartridge::drive`) is a plain
//! field that stays zero.

use alloc::boxed::Box;
use top_6502::{AccessKind, Proposal};
use top_state::{MemBlock, file::PowerOn};

use super::Mapper;
use crate::cart::elf::{ElfDebug, ElfOptions, Runtime};

// The ELF entry points stay out of line: inlined, the runtime's clock and queue code made
// `Mapper::clock` too large to inline into the per-cycle strobe (+1.5% host instructions on
// every other cartridge). `inline(never)` here is not a hint on the mapper bus path. ELF has no
// clock hook of its own: `arm_time` stores the cycle's time like every ARM board and
// `elf_address` passes it on, so `Mapper::clock` is the same code as without ELF.
impl Mapper {
    /// Links and starts an ELF image. The caller has checked the header.
    pub(super) fn elf_attach(
        &mut self,
        path: [u8; 4],
        power: PowerOn,
        options: ElfOptions,
    ) -> Result<(), crate::cart::elf::ElfError> {
        let runtime = Runtime::new(&self.rom, options, path, power)?;
        self.elf = Some(Box::new(runtime));
        Ok(())
    }

    /// The address of a cycle: runs the Arm, consumes a queued transaction.
    #[inline(never)]
    pub(super) fn elf_address(&mut self, cycle: Proposal) {
        if let Some(runtime) = self.elf.as_mut() {
            // The board refreshed `bus_time` through `Cartridge::clock` just before this cycle.
            runtime.clock(self.bus_time.0, self.bus_time.1);
            runtime.address(cycle.pin_address);
            self.drive_or = runtime.drive().unwrap_or(0);
        }
    }

    /// A read with A12 high: the driven byte or the open bus.
    #[inline(never)]
    pub(super) fn elf_read(&self, residue: u8) -> u8 {
        self.elf.as_ref().map_or(residue, |rt| rt.read(residue))
    }

    /// The resolved byte of a finished cycle.
    #[inline(never)]
    pub(super) fn elf_data(&mut self, cycle: Proposal, byte: u8) {
        if let Some(runtime) = self.elf.as_mut() {
            runtime.data(cycle.pin_address, cycle.kind == AccessKind::DataRead, byte);
        }
    }

    /// Power cycle of the cartridge: relinks from the pristine image.
    pub(super) fn elf_power_on(&mut self, power: PowerOn) {
        if let Some(runtime) = self.elf.as_mut() {
            runtime.power_on(&self.rom, power);
            self.drive_or = runtime.drive().unwrap_or(0);
        }
    }

    /// Reloads the live cartridge state from its blocks, which the framework restored first.
    pub(super) fn elf_restore(&mut self) {
        if let Some(runtime) = self.elf.as_mut() {
            runtime.restore();
            self.drive_or = runtime.drive().unwrap_or(0);
        }
    }

    /// The cartridge as a debugger sees it, `None` on other boards.
    #[must_use]
    pub fn elf_debug(&self) -> Option<ElfDebug> {
        self.elf.as_ref().map(|runtime| runtime.debug())
    }

    /// One byte of the program's address space, with no side effect.
    #[must_use]
    pub fn elf_memory(&self, address: u32) -> Option<u8> {
        self.elf.as_ref()?.memory(address)
    }

    /// The options of the ELF cartridge, `None` on other boards.
    #[must_use]
    pub fn elf_options(&self) -> Option<ElfOptions> {
        self.elf.as_ref().map(|runtime| runtime.options())
    }

    /// Selects the options of the ELF cartridge. They take effect at the next power cycle.
    pub fn set_elf_options(&mut self, options: ElfOptions) {
        if let Some(runtime) = self.elf.as_mut() {
            runtime.set_options(options);
        }
    }

    /// Visits the savestate blocks of an ELF cartridge: state, data, stack and queue.
    pub fn elf_blocks(&self, mut f: impl FnMut(&MemBlock)) {
        if let Some(runtime) = self.elf.as_ref() {
            runtime.blocks(&mut f);
        }
    }

    /// Visits the savestate blocks of an ELF cartridge mutably.
    pub fn elf_blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        if let Some(runtime) = self.elf.as_mut() {
            runtime.blocks_mut(&mut f);
        }
    }
}

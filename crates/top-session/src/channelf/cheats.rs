// SPDX-License-Identifier: MPL-2.0
//! Channel F memory for achievements and byte-wide RAM codes.
//!
//! 1. Console 57 flattens the 64 scratch registers, 2 KiB of video, the
//!    entire 16-bit program bus and 1,024 optional one-bit cells in that
//!    order (official API, \[1]). The bus includes the currently selected ROM
//!    bank and reads high where undriven (U-4084).
//! 2. The reference frontend exposes one byte per cell at the inverted
//!    port pin levels (single-source, \[2]). Only the first 2,048 cells fit
//!    the achievement window. The 2102 also has one byte per address.
//! 3. Codes use the same addresses. Validate the entire list against the
//!    installed board before replacing any active codes. Only their effects
//!    enter saved state. Writes occur at field entry.
//!
//! References:
//! 1. `top-rcheevos/vendor/rcheevos/src/rcheevos/consoleinfo.c:421-434`.
//! 2. `FreeChaF` at `76c7a84f`, `src/libretro.c:161-164` and
//!    `src/video.c:21,75,81`, read for memory layout only.

use alloc::{vec, vec::Vec};

use top_cheats::{DecodeError, Patch, Patches, System};
use top_core::channelf::{ChannelFExt, Machine};
use top_host_api::{AchievementConsole, AchievementMemory, AddressSpace, MemoryDescriptor};

use super::ChannelFSession;

const VIDEO: u32 = 0x40;
const BUS: u32 = 0x840;
const BITS: u32 = 0x01_0840;
const END: u32 = BITS + 1024;

/// Both RAM views use flat achievement addresses.
pub(super) fn descriptors(machine: &Machine) -> Vec<MemoryDescriptor> {
    let scratch = MemoryDescriptor {
        space: AddressSpace(0),
        start: 0,
        len: u64::from(VIDEO),
        read_only: false,
        big_endian: false,
    };
    let mut regions = vec![scratch];
    if let Some(ram) = machine.slot().ram() {
        let start = machine
            .slot()
            .smi()
            .map_or(BITS, |board| BUS + u32::from(board.ram_base()));
        regions.push(MemoryDescriptor {
            start: u64::from(start),
            len: ram.len() as u64,
            ..scratch
        });
    }
    regions
}

fn read(machine: &Machine, address: u32) -> Option<u8> {
    match address {
        0..VIDEO => Some(machine.board().cpu().registers().scratchpad[address as usize]),
        VIDEO..BUS => machine
            .board()
            .video()
            .cells()
            .get((address - VIDEO) as usize)
            .map(|cell| cell ^ 3),
        BUS..BITS => Some(machine.program_byte(u16::try_from(address - BUS).ok()?)),
        BITS..END if machine.slot().smi().is_none() => {
            machine.slot().ram()?.get((address - BITS) as usize)
        }
        _ => None,
    }
}

impl AchievementMemory for ChannelFSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::ChannelF)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let mut count = 0;
        for (addr, byte) in (address..END).zip(out) {
            let Some(value) = read(self.system.machine(), addr) else {
                break;
            };
            *byte = value;
            count += 1;
        }
        count
    }
}

/// Physical byte offset in the scratchpad or the mounted RAM.
fn writable(machine: &Machine, address: u32) -> Option<usize> {
    match address {
        0..VIDEO => Some(address as usize),
        BUS..BITS => machine
            .slot()
            .smi()?
            .ram_offset(u16::try_from(address - BUS).ok()?),
        BITS..END if machine.slot().smi().is_none() && machine.slot().ram().is_some() => {
            Some((address - BITS) as usize)
        }
        _ => None,
    }
}

impl ChannelFSession {
    /// Writable cartridge addresses for the host's cheat editor. ROM can
    /// cover the beginning of a RAM packet. The multi-cartridge switches
    /// banks below RAM, so this range stays fixed throughout the session.
    #[must_use]
    pub fn cartridge_ram_codes(&self) -> Option<core::ops::Range<u32>> {
        let region = self.memory.get(1)?;
        let start = u32::try_from(region.start).ok()?;
        let limit = if start == BITS { END } else { BITS };
        let end = limit.min(start.checked_add(u32::try_from(region.len).ok()?)?);
        let first = (start..end).find(|&addr| writable(self.system.machine(), addr).is_some())?;
        Some(first..end)
    }

    #[must_use]
    pub const fn cheats(&self) -> &Patches {
        &self.cheats
    }

    /// Install byte writes for subsequent fields.
    ///
    /// # Errors
    /// Refuses any code outside the scratchpad or mounted cartridge RAM.
    pub fn set_patches(&mut self, patches: Patches) -> Result<(), DecodeError> {
        patches.validate_for(System::ChannelF)?;
        for patch in patches.ram_writes() {
            let Patch::RamByte { address, .. } = *patch else {
                return Err(DecodeError::OutOfRange("byte-wide RAM"));
            };
            writable(self.system.machine(), address)
                .ok_or(DecodeError::OutOfRange("cartridge RAM"))?;
        }
        self.cheats = patches;
        Ok(())
    }

    pub(super) fn apply_cheats(&mut self) -> Result<(), top_state::StateError> {
        for patch in self.cheats.ram_writes() {
            if let Patch::RamByte { address, value } = *patch {
                let offset = writable(self.system.machine(), address)
                    .ok_or(top_state::StateError::InvalidScalar)?;
                self.system
                    .channelf_write_ram(address >= BUS, offset, value)?;
            }
        }
        Ok(())
    }
}

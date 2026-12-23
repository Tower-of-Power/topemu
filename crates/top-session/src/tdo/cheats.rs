// SPDX-License-Identifier: MPL-2.0
use top_cheats::{Memory, Patches, Support, System as CheatSystem, apply_ram};
use top_core::{
    Time,
    tdo::{debug::RamBlock, prelude::*},
};

use super::{System, Tdo, TdoSession, debug::HOST_VRAM, writers::Writers};

const SUPPORT: Support = Support {
    ram: true,
    rom: false,
};

impl TdoSession {
    /// Replace the session's RAM cheats. Refuses the whole set if any
    /// patch is invalid or the integrity gate is closed.
    pub fn set_cheats(&mut self, patches: Patches) -> Support {
        if self.gate.check().is_err() || patches.validate_for(CheatSystem::Tdo).is_err() {
            return Support::NONE;
        }
        self.cheats = patches;
        self.taint_for_cheats();
        SUPPORT
    }

    /// The enabled cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &Patches {
        &self.cheats
    }

    pub(super) fn taint_for_cheats(&mut self) {
        if !self.cheats.is_empty() {
            self.gate.record_outside_write();
        }
    }

    /// `log` keeps the writes for the last writer.
    pub(super) fn apply_field_cheats(&mut self, log: bool) {
        if !self.cheats.ram_is_empty() {
            let mut ram = Ram {
                cut: self.system.cut(),
                system: &mut self.system,
                writers: self.debug.writers.as_mut().filter(|_| log),
            };
            apply_ram(CheatSystem::Tdo, &self.cheats, &mut ram);
        }
    }
}

struct Ram<'a> {
    system: &'a mut System<Tdo>,
    writers: Option<&'a mut Writers>,
    cut: Time,
}

impl Ram<'_> {
    fn write(&mut self, address: u32, bytes: &[u8]) {
        if !self.system.tdo_write_host_ram(address, bytes) {
            return;
        }
        if let Some(writers) = &mut self.writers {
            let (block, offset) = address
                .checked_sub(HOST_VRAM)
                .map_or((RamBlock::Dram, address), |offset| (RamBlock::Vram, offset));
            writers.record_host(block, offset, bytes, self.cut);
        }
    }
}

impl Memory for Ram<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        self.write(address, &[value]);
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        self.write(address, &bytes);
    }
}

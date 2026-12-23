// SPDX-License-Identifier: MPL-2.0
use top_cheats::{Memory, Patches, Support, System as CheatSystem, apply_ram};
use top_core::tdo::prelude::*;

use super::{System, Tdo, TdoSession};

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

    pub(super) fn taint_for_cheats(&mut self) {
        if !self.cheats.is_empty() {
            self.gate.record_outside_write();
        }
    }

    pub(super) fn apply_field_cheats(&mut self) {
        if !self.cheats.ram_is_empty() {
            apply_ram(CheatSystem::Tdo, &self.cheats, &mut Ram(&mut self.system));
        }
    }
}

struct Ram<'a>(&'a mut System<Tdo>);

impl Memory for Ram<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        let _ = self.0.tdo_write_host_ram(address, &[value]);
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        let _ = self.0.tdo_write_host_ram(address, &bytes);
    }
}

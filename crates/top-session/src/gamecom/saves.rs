// SPDX-License-Identifier: MPL-2.0
//! The extended RAM as a declared save medium of the console (ADR-0070).
//!
//! The cell keeps it, so it belongs to the console and every cartridge sees the
//! same bytes (U-4451).

use top_core::gamecom::Machine;
use top_host_api::{DevicePath, SaveId};

use super::GamecomSession;
use crate::save_set::{Lineage, SaveSet};

/// The extended RAM: the first row of the family's list.
pub const EXTENDED_RAM: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};

fn bytes(machine: &Machine) -> &[u8] {
    machine.board().memory.extended.bytes()
}

/// The set of a console that starts with these contents.
pub(super) fn set(machine: &Machine) -> SaveSet {
    let mut set = SaveSet::new();
    set.add(EXTENDED_RAM, bytes(machine));
    set
}

impl GamecomSession {
    /// The extended RAM at the cut.
    #[must_use]
    pub fn extended_ram(&self) -> &[u8] {
        bytes(self.system.machine())
    }

    /// What of the extended RAM still has to reach the disk.
    #[must_use]
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    /// The RAM at the end of a frame is what the file should hold.
    pub(super) fn confirm_extended_ram(&mut self) {
        let ram = bytes(self.system.machine());
        self.saves.confirm(EXTENDED_RAM, ram);
    }

    /// The machine took a state, with the RAM of that time.
    pub(super) fn restored_extended_ram(&mut self, lineage: Lineage) {
        let ram = bytes(self.system.machine());
        self.saves.restored(EXTENDED_RAM, ram, lineage);
    }
}

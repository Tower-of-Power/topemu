// SPDX-License-Identifier: MPL-2.0
//! The battery RAM of the game pak as a declared save medium (ADR-0070).

use top_host_api::{DevicePath, SaveId};

use super::VbSession;
use crate::save_set::{Lineage, SaveSet};

/// The battery RAM: the first row of the family's list.
pub const PAK_SAVE: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};

/// The set of a session that starts with this RAM.
pub(super) fn set(ram: Option<&[u8]>) -> SaveSet {
    let mut set = SaveSet::new();
    if let Some(ram) = ram {
        set.add(PAK_SAVE, ram);
    }
    set
}

impl VbSession {
    /// The battery RAM at the cut, if the pak has one.
    #[must_use]
    pub fn battery_ram(&self) -> Option<&[u8]> {
        let pak = &self.system.machine().parts().pak;
        pak.ram().map(top_state::MemBlock::bytes)
    }

    /// What of the battery RAM still has to reach the disk.
    #[must_use]
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    /// The RAM at the end of a frame is what the file should hold.
    pub(super) fn confirm_battery(&mut self) {
        let pak = &self.system.machine().parts().pak;
        if let Some(ram) = pak.ram() {
            self.saves.confirm(PAK_SAVE, ram.bytes());
        }
    }

    /// The machine took a state, with the RAM of that time.
    pub(super) fn restored_battery(&mut self, lineage: Lineage) {
        let pak = &self.system.machine().parts().pak;
        if let Some(ram) = pak.ram() {
            self.saves.restored(PAK_SAVE, ram.bytes(), lineage);
        }
    }
}

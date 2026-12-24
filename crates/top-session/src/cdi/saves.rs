// SPDX-License-Identifier: MPL-2.0
//! The battery RAM as a save medium (ADR-0070, note 4 of the module header).

use alloc::vec::Vec;

use top_core::{System, cdi::Cdi};
use top_host_api::{DevicePath, SaveId, StateContext};

use super::CdiSession;
use crate::save_set::{Lineage, SaveSet};

/// The first and only medium of the family.
pub const NVRAM: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};

/// What the set was told last.
pub(super) struct Told {
    image: Vec<u8>,
    /// `None` after a step back over a date write: the date is due again.
    pub(super) date_writes: Option<u64>,
}

impl Told {
    pub(super) fn of(system: &System<Cdi>) -> Self {
        let battery = system.machine().board().battery();
        Self {
            image: battery.image().to_vec(),
            date_writes: Some(battery.date_writes()),
        }
    }
}

impl CdiSession {
    /// The save media, for the runtime.
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    /// Tells the set what the program wrote. At a confirmed cut only.
    pub(super) fn confirm_saves(&mut self) {
        let battery = self.system.machine().board().battery();
        if self.told.date_writes != Some(battery.date_writes())
            || battery.changed_since(&self.told.image)
        {
            self.told = Told::of(&self.system);
            self.saves.confirm(NVRAM, &self.told.image);
        }
    }

    /// Tells the set that a state was loaded. One of this instance is a step
    /// back in the session's own time, and the next confirmed cut goes on
    /// from there.
    pub(super) fn saves_restored(&mut self, context: StateContext) {
        let battery = self.system.machine().board().battery();
        if context == StateContext::SameInstance {
            // The count can come back to the same number with another date.
            if self.told.date_writes != Some(battery.date_writes()) {
                self.told.date_writes = None;
            }
        } else if battery.changed_since(&self.told.image) {
            self.told = Told::of(&self.system);
            self.saves
                .restored(NVRAM, &self.told.image, Lineage::Foreign);
        } else {
            // Another time alone is no other save data.
            self.told.date_writes = Some(battery.date_writes());
        }
    }
}

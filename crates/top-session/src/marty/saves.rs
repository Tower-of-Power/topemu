// SPDX-License-Identifier: MPL-2.0
//! Two independent console memories. The clock file travels with settings.
//! A foreign state can detach one memory while the other stays attached.
//! Keep the old clock for any outstanding write of the detached settings.

use top_core::{
    System,
    marty::{Kept, Marty},
};
use top_host_api::{DevicePath, SaveId, StateContext, Time};

use super::MartySession;
use crate::save_set::{Lineage, SaveSet};

pub const SETTINGS: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};
pub const BACKUP: SaveId = SaveId {
    decl: 1,
    ..SETTINGS
};

/// A runtime stamps this copy, never the live chip of a predicted frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfirmedClock {
    pub chip: Kept,
    pub cut: Time,
    /// Changes at a date write or when another timeline supplies a clock.
    pub revision: u64,
    writes: u64,
}

impl ConfirmedClock {
    pub(super) fn at(system: &System<Marty>) -> Self {
        let clock = system.machine().clock();
        Self {
            chip: clock.kept(),
            cut: system.cut(),
            revision: 0,
            writes: clock.date_writes(),
        }
    }
}

impl MartySession {
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    #[must_use]
    pub fn confirmed_clock(&self) -> ConfirmedClock {
        if self.saves.detached(SETTINGS).is_some() {
            self.detached_clock.unwrap_or(self.clock)
        } else {
            self.clock
        }
    }

    pub(super) fn confirm_saves(&mut self) {
        let memory = self.system.machine().memory().battery_backed();
        for (id, block) in [SETTINGS, BACKUP].into_iter().zip(memory) {
            self.saves.confirm(id, block.bytes());
        }
        let mut clock = ConfirmedClock::at(&self.system);
        let changed = clock.writes != self.clock.writes;
        if changed {
            self.saves.touch(SETTINGS);
        }
        clock.revision = self
            .clock
            .revision
            .wrapping_add(u64::from(changed || clock.cut.edge < self.clock.cut.edge));
        self.clock = clock;
    }

    pub(super) fn saves_restored(&mut self, context: StateContext) {
        if context == StateContext::SameInstance {
            return;
        }
        let attached = self.saves.detached(SETTINGS).is_none();
        let memory = self.system.machine().memory().battery_backed();
        for (id, block) in [SETTINGS, BACKUP].into_iter().zip(memory) {
            self.saves.restored(id, block.bytes(), Lineage::Foreign);
        }
        if attached && self.saves.detached(SETTINGS).is_some() {
            self.detached_clock = Some(self.clock);
        }
        self.clock = ConfirmedClock {
            revision: self.clock.revision.wrapping_add(1),
            ..ConfirmedClock::at(&self.system)
        };
    }
}

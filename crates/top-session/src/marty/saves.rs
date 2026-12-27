// SPDX-License-Identifier: MPL-2.0
//! Two independent console memories. The clock file travels with settings.
//! A foreign state can detach one memory while the other stays attached.
//! Keep the old clock for any outstanding write of the detached settings.
//! The mounted floppy has a separate content save. Export its differences
//! only at retained cuts, including the first one after a rewind.

use top_core::{
    System,
    marty::{Kept, Machine, Marty},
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
pub const FLOPPY: SaveId = SaveId {
    decl: 2,
    ..SETTINGS
};

pub(super) fn mount_floppy(saves: &mut SaveSet, machine: &Machine) -> Option<u64> {
    let disk = machine.disk();
    disk.image()?;
    saves.add(FLOPPY, &disk.overlay());
    Some(disk.revision())
}

fn floppy_image(machine: &Machine) -> alloc::vec::Vec<u8> {
    let disk = machine.disk();
    let mut bytes = disk.overlay();
    // A state brings the drive's switch. With a protected D88 the drive
    // cannot tell us the player's setting, so keep the launch setting.
    if disk.image().is_some_and(|image| !image.protected()) {
        bytes[0] = u8::from(machine.peek_io().floppy.drive().protected);
    }
    bytes
}

/// A runtime stamps this copy, never the live chip of a predicted frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfirmedClock {
    pub chip: Kept,
    /// Emulated time for the stamp, including earlier power cycles.
    pub cut: Time,
    /// Changes at a date write or when another timeline supplies a clock.
    pub revision: u64,
}

impl ConfirmedClock {
    pub(super) fn at(system: &System<Marty>) -> Self {
        let clock = system.machine().clock();
        Self {
            chip: clock.kept(),
            cut: system.cut(),
            revision: 0,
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
        let machine = self.system.machine();
        let disk = machine.disk();
        if disk.image().is_some() && self.floppy_revision != Some(disk.revision()) {
            self.saves.confirm(FLOPPY, &floppy_image(machine));
            self.floppy_revision = Some(disk.revision());
        }
        let mut clock = ConfirmedClock::at(&self.system);
        let writes = self.system.machine().clock().date_writes();
        let changed = self.date_writes != Some(writes);
        self.date_writes = Some(writes);
        if changed && self.persist_clock {
            self.saves.touch(SETTINGS);
        }
        clock.cut.edge = self.clock_offset.saturating_add(clock.cut.edge);
        clock.revision = self.clock.revision.wrapping_add(u64::from(changed));
        self.clock = clock;
    }

    pub(super) fn saves_restored(&mut self, context: StateContext) {
        let writes = self.system.machine().clock().date_writes();
        if context == StateContext::SameInstance {
            // A replay can reach the same count with a different date. Wait
            // for a retained cut before telling the store about the change.
            if self.date_writes != Some(writes) {
                self.date_writes = None;
            }
            return;
        }
        self.date_writes = Some(writes);
        self.clock_offset = 0;
        let attached = self.saves.detached(SETTINGS).is_none();
        let clock = ConfirmedClock::at(&self.system);
        let [settings, backup] = self.system.machine().memory().battery_backed();
        // A guest may have set only the date. Even when the RAM is identical,
        // an outstanding write must keep the clock from before the load.
        self.saves.restored_with_clock(
            SETTINGS,
            settings.bytes(),
            Lineage::Foreign,
            self.persist_clock && clock.chip != self.clock.chip,
        );
        self.saves
            .restored(BACKUP, backup.bytes(), Lineage::Foreign);
        let machine = self.system.machine();
        if machine.disk().image().is_some() {
            self.saves
                .restored(FLOPPY, &floppy_image(machine), Lineage::Foreign);
            self.floppy_revision = Some(machine.disk().revision());
        }
        if attached && self.saves.detached(SETTINGS).is_some() {
            self.detached_clock = Some(self.clock);
        }
        self.clock = ConfirmedClock {
            revision: self.clock.revision.wrapping_add(1),
            ..clock
        };
    }
}

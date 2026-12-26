// SPDX-License-Identifier: MPL-2.0
//! Two independent batteries of the console (ADR-0070 §3.1). Only the
//! parameter memory has a clock part, kept beside its 256 raw bytes.

use top_core::{
    System,
    pippin::{Pippin, PippinExt},
};
use top_host_api::{DevicePath, SaveId, StateContext, Time};

use super::PippinSession;
use crate::save_set::{Lineage, SaveSet};

pub const FLASH: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};
pub const PARAMETER_RAM: SaveId = SaveId { decl: 1, ..FLASH };

/// The runtime may request a clock write while the machine is ahead of
/// the last confirmed cut. Keep that cut's clock with its memory.
pub(super) struct Confirmed {
    cut: Time,
    seconds: u32,
    writes: u64,
    foreign: bool,
}

impl Confirmed {
    pub(super) fn new(system: &System<Pippin>) -> Self {
        Self {
            cut: system.cut(),
            seconds: system.pippin_kept().seconds,
            writes: system.pippin_date_writes(),
            foreign: false,
        }
    }
}

impl PippinSession {
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    /// The confirmed cut, seconds since 1904, date-write count and whether
    /// the runtime must start a new clock base after loading another state.
    pub fn confirmed_clock(&mut self) -> (Time, u32, u64, bool) {
        let clock = &mut self.clock;
        (
            clock.cut,
            clock.seconds,
            clock.writes,
            core::mem::take(&mut clock.foreign),
        )
    }

    pub(super) fn confirm_saves(&mut self) {
        self.saves
            .confirm(FLASH, self.system.pippin_flash().bytes());
        self.saves
            .confirm(PARAMETER_RAM, &self.system.pippin_kept().parameters);
        let mut clock = Confirmed::new(&self.system);
        if clock.writes != self.clock.writes {
            self.saves.touch(PARAMETER_RAM);
        }
        clock.foreign = self.clock.foreign;
        self.clock = clock;
    }

    pub(super) fn saves_restored(&mut self, context: StateContext) {
        if context == StateContext::SameInstance {
            return;
        }
        self.saves
            .restored(FLASH, self.system.pippin_flash().bytes(), Lineage::Foreign);
        self.saves.restored(
            PARAMETER_RAM,
            &self.system.pippin_kept().parameters,
            Lineage::Foreign,
        );
        self.clock = Confirmed::new(&self.system);
        self.clock.foreign = true;
    }
}

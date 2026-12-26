// SPDX-License-Identifier: MPL-2.0
//! Two independent batteries of the console (ADR-0070 §3.1). Only the
//! parameter memory has a clock part, kept beside its 256 raw bytes.

use top_core::{
    System,
    pippin::{Pippin, PippinExt},
};
use top_host_api::{DevicePath, SaveId, StateContext, Time, clock::ClockBase};

use super::{HZ, PippinSession};
use crate::save_set::{Lineage, SaveSet};

pub const FLASH: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};
pub const PARAMETER_RAM: SaveId = SaveId { decl: 1, ..FLASH };

/// The runtime may request a clock write while the machine is ahead of
/// the last confirmed cut. Keep that cut's clock with its memory.
#[derive(Clone, Copy)]
pub(super) struct Confirmed {
    cut: Time,
    seconds: u32,
    writes: u64,
    /// K2 and K3 span power cycles. The machine's own counters start at
    /// zero each time, so add the confirmed counters of earlier runs.
    previous_ticks: u64,
    previous_writes: u64,
    base: Option<ClockBase>,
    foreign: bool,
}

impl Confirmed {
    pub(super) fn new(system: &System<Pippin>) -> Self {
        Self {
            cut: system.cut(),
            seconds: system.pippin_kept().seconds,
            writes: system.pippin_date_writes(),
            previous_ticks: 0,
            previous_writes: 0,
            base: None,
            foreign: false,
        }
    }

    pub(super) fn reading(&self) -> (Time, u32, u64) {
        (
            Time::pippin(self.previous_ticks.saturating_add(self.cut.edge)),
            self.seconds,
            self.previous_writes.wrapping_add(self.writes),
        )
    }

    // Compare the setting, discounting the seconds that the Cuda ticked
    // since power-on (including its wrap in 2040).
    fn setting(&self) -> u32 {
        let elapsed =
            u32::try_from(self.cut.edge / HZ).expect("Pippin horizon fits in u32 seconds");
        self.seconds.wrapping_sub(elapsed)
    }

    fn follow(&mut self, utc: u64) -> (u32, u64) {
        let (cut, seconds, writes) = self.reading();
        let base = self
            .base
            .get_or_insert_with(|| ClockBase::new(utc, cut, writes));
        if core::mem::take(&mut self.foreign) {
            *base = ClockBase::new(utc, cut, writes);
        } else {
            base.follow(utc, cut, writes);
        }
        (seconds, base.stamp(utc, cut, HZ))
    }
}

impl PippinSession {
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    /// Enable clock persistence at launch and follow confirmed cuts (K3).
    /// A fixed start never calls this.
    pub fn follow_clock(&mut self, utc: u64) {
        self.clock.follow(utc);
    }

    /// The seconds since 1904 and UTC stamp for the authorized RAM image.
    /// Keep following the loaded timeline independently in case the player
    /// later chooses to keep its saves.
    pub fn clock_for_save(&mut self, utc: u64) -> Option<(u32, u64)> {
        self.clock.base?;
        let live = self.clock.follow(utc);
        if self.saves.detached(PARAMETER_RAM).is_some() {
            return self.detached_clock.as_mut().map(|clock| clock.follow(utc));
        }
        Some(live)
    }

    pub(super) fn confirm_saves(&mut self) {
        self.saves
            .confirm(FLASH, self.system.pippin_flash().bytes());
        self.saves
            .confirm(PARAMETER_RAM, &self.system.pippin_kept().parameters);
        let writes = self.system.pippin_date_writes();
        if self.clock.base.is_some() && writes != self.clock.writes {
            self.saves.touch(PARAMETER_RAM);
        }
        self.clock.cut = self.system.cut();
        self.clock.seconds = self.system.pippin_kept().seconds;
        self.clock.writes = writes;
    }

    pub(super) fn saves_restored(&mut self, context: StateContext) {
        if context == StateContext::SameInstance {
            return;
        }
        self.saves
            .restored(FLASH, self.system.pippin_flash().bytes(), Lineage::Foreign);
        let mut loaded = Confirmed::new(&self.system);
        loaded.base = self.clock.base;
        loaded.foreign = true;
        let attached = self.saves.detached(PARAMETER_RAM).is_none();
        self.saves.restored_with_clock(
            PARAMETER_RAM,
            &self.system.pippin_kept().parameters,
            Lineage::Foreign,
            loaded.base.is_some() && self.clock.setting() != loaded.setting(),
        );
        if attached && self.saves.detached(PARAMETER_RAM).is_some() {
            self.detached_clock = Some(self.clock);
        }
        self.clock = loaded;
    }

    /// Keep the session clock base across a power cycle. A new counter
    /// starting at zero is neither a guest write nor a foreign load.
    pub(super) fn restart_clock(&mut self) {
        let clock = &mut self.clock;
        clock.previous_ticks = clock.previous_ticks.saturating_add(clock.cut.edge);
        clock.previous_writes = clock.previous_writes.wrapping_add(clock.writes);
        clock.cut = Time::pippin(0);
        clock.writes = 0;
    }
}

#[test]
fn pippin_clock_setting_discounts_ticks_even_when_cuda_seconds_wrap() {
    let mut clock = Confirmed {
        cut: Time::pippin(HZ.get() - 1),
        seconds: u32::MAX,
        writes: 0,
        previous_ticks: 0,
        previous_writes: 0,
        base: None,
        foreign: false,
    };
    let before = clock.setting();
    clock.cut = Time::pippin(HZ.get());
    clock.seconds = 0;
    assert_eq!(clock.setting(), before);
    clock.seconds = 123;
    assert_ne!(clock.setting(), before);
}

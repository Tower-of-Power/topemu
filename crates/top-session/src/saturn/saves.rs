// SPDX-License-Identifier: MPL-2.0
//! The console battery (ADR-0070 C4, C5 and T4). The four settings are
//! compared with RAM. The running date is sampled, but only SETTIME makes
//! it dirty. A close needs the latest retained cut. A write needs the cut
//! of its revision, even across a load or a later write of the date.
//!
//! The set can have at most two writes: the target and one pending retry.
//! Keep their clocks here, outside the machine and its state files.

use core::num::NonZeroU64;

use top_core::{
    System,
    saturn::{Battery, Saturn, SaturnExt},
};
use top_host_api::{
    DevicePath, SaveId, Time,
    clock::{ClockBase, ClockSource, ClockValue},
};

use super::SaturnSession;
use crate::save_set::{Lineage, SaveSet};

pub const BACKUP: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};

#[derive(Clone, Copy)]
struct Clock {
    battery: Battery,
    cut: Time,
    base: Option<ClockBase>,
    // The chip counter restarts on power-up. This one spans power cycles.
    date_revision: u64,
}

impl Clock {
    fn new(system: &System<Saturn>) -> Self {
        Self {
            battery: system.saturn_clock_battery(),
            cut: system.cut(),
            base: None,
            date_revision: 0,
        }
    }

    fn follow(&mut self, utc: u64) -> ClockBase {
        let base = self
            .base
            .get_or_insert_with(|| ClockBase::new(utc, self.cut, self.date_revision));
        base.follow(utc, self.cut, self.date_revision);
        *base
    }
}

#[derive(Clone, Copy)]
struct Target {
    revision: u64,
    clock: Clock,
    // Freeze even a stamp capped by fast-forward on the first attempt.
    stamp: Option<u64>,
}

pub(super) struct Persistence {
    set: SaveSet,
    fixed: bool,
    confirmed: Clock,
    target: Target,
    pending: Option<Target>,
    offset: u64,
    date_writes: Option<u64>,
}

impl Persistence {
    pub(super) fn new(system: &System<Saturn>, source: ClockSource, mut set: SaveSet) -> Self {
        let confirmed = Clock::new(system);
        set.add_with_sidecar(BACKUP, system.saturn_backup(), &confirmed.battery.memory);
        let fixed = source == ClockSource::Fixed;
        if source == ClockSource::Entered {
            set.touch(BACKUP);
        }
        Self {
            target: Target {
                revision: set.revision(BACKUP).expect("just registered"),
                clock: confirmed,
                stamp: None,
            },
            set,
            fixed,
            confirmed,
            pending: None,
            offset: 0,
            date_writes: Some(system.saturn_date_writes()),
        }
    }

    fn capture(&mut self, revision: u64) {
        if self.target.revision == revision {
            return;
        }
        if self.set.pending_revision(BACKUP) == Some(self.target.revision) {
            self.pending = Some(self.target);
        }
        self.target = Target {
            revision,
            clock: self.confirmed,
            stamp: None,
        };
    }

    pub(super) fn confirm(&mut self, system: &System<Saturn>) {
        let writes = system.saturn_date_writes();
        let clock = &mut self.confirmed;
        clock.battery = system.saturn_clock_battery();
        clock.cut = Time::saturn(self.offset.saturating_add(system.cut().edge));
        self.set
            .confirm_with_sidecar(BACKUP, system.saturn_backup(), &clock.battery.memory);
        if self.date_writes != Some(writes) && !self.fixed {
            clock.date_revision = clock.date_revision.wrapping_add(1);
            self.set.touch(BACKUP);
        }
        self.date_writes = Some(writes);
        if self.set.detached(BACKUP).is_none()
            && let Some(revision) = self.set.revision(BACKUP)
        {
            self.capture(revision);
        }
    }

    pub(super) fn restored(&mut self, system: &System<Saturn>, lineage: Lineage) {
        let writes = system.saturn_date_writes();
        if lineage == Lineage::Retained {
            // A replay can reach the same write count with another date.
            if self.date_writes != Some(writes) {
                self.date_writes = None;
            }
            return;
        }
        let clock = Clock::new(system);
        let image = system.saturn_backup();
        self.set
            .restored_with_sidecar(BACKUP, image, &clock.battery.memory, lineage);
        // A state may also bring a different date and identical settings.
        if !self.fixed
            && self.confirmed.battery != clock.battery
            && self.set.detached(BACKUP).is_none()
        {
            self.set.restored_with_clock(BACKUP, image, lineage, true);
        }
        self.confirmed = clock;
        self.offset = 0;
        self.date_writes = Some(writes);
    }

    pub(super) fn power_cycle(&mut self, old: &System<Saturn>, next: &System<Saturn>) {
        self.offset = self.offset.saturating_add(old.cut().edge);
        self.date_writes =
            (self.date_writes == Some(old.saturn_date_writes())).then(|| next.saturn_date_writes());
    }
}

impl SaturnSession {
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.persistence.set
    }

    /// The last confirmed SMPC image, including a detached console's settings.
    #[must_use]
    pub const fn battery(&self) -> Battery {
        self.persistence.confirmed.battery
    }

    /// What the clock shows at the current cut. Restoring an earlier cut
    /// changes this reading immediately, before the next save confirmation.
    #[must_use]
    pub fn clock_value(&self) -> ClockValue {
        let [century, year, mixed, day, hour, minute, second] =
            self.system.saturn_clock_battery().clock;
        let bcd = |byte: u8| (byte >> 4) * 10 + (byte & 15);
        ClockValue::date(
            u16::from(bcd(century)) * 100 + u16::from(bcd(year)),
            mixed & 15,
            bcd(day),
            [bcd(hour), bcd(minute), bcd(second)],
        )
    }

    /// Supply the host instant at launch, after a load or at a retained cut.
    pub fn follow_clock(&mut self, utc: u64) {
        let p = &mut self.persistence;
        p.confirmed.follow(utc);
        p.target.clock.follow(utc);
    }

    /// Clock-only flush at close. A detached console cannot replace the file.
    pub fn save_clock(&mut self, utc: u64) -> Option<(Battery, u64)> {
        let hz = self.ticks_per_second();
        let p = &mut self.persistence;
        if p.fixed || p.set.detached(BACKUP).is_some() {
            return None;
        }
        let clock = &mut p.confirmed;
        let stamp = clock.follow(utc).stamp(utc, clock.cut, hz);
        Some((clock.battery, stamp))
    }

    /// Pair an offer with its confirmed clock and original stamp.
    pub fn save_clock_revision(
        &mut self,
        revision: u64,
        sidecar: &[u8],
        utc: u64,
    ) -> Option<(Battery, u64)> {
        let hz = self.ticks_per_second();
        let p = &mut self.persistence;
        if p.fixed || p.set.pending_revision(BACKUP) != Some(revision) {
            return None;
        }
        let target = if p.target.revision == revision {
            &mut p.target
        } else {
            p.pending.as_mut().filter(|t| t.revision == revision)?
        };
        let clock = &mut target.clock;
        if sidecar != clock.battery.memory {
            return None;
        }
        let stamp = target
            .stamp
            .get_or_insert_with(|| clock.follow(utc).stamp(utc, clock.cut, hz));
        Some((clock.battery, *stamp))
    }

    /// The runtime has kept the detached RAM and settings together.
    pub fn save_kept(&mut self, revision: u64) {
        let p = &mut self.persistence;
        if p.set.detached(BACKUP).is_none() && p.set.revision(BACKUP) == Some(revision) {
            p.capture(revision);
        }
    }

    /// Keep a detached console from a host that manages its own file lock.
    #[must_use]
    pub fn keep_backup(&mut self) -> bool {
        let p = &mut self.persistence;
        let Some(image) = p
            .set
            .image(BACKUP)
            .filter(|_| p.set.detached(BACKUP).is_some())
        else {
            return false;
        };
        let image = image.to_vec();
        if !p
            .set
            .keep_with_sidecar(BACKUP, &image, &p.confirmed.battery.memory)
        {
            return false;
        }
        if let Some(revision) = p.set.revision(BACKUP) {
            self.save_kept(revision);
        }
        true
    }

    /// The clock rate is a property of the area, independent of the dot mode.
    ///
    /// # Panics
    /// Only if a board timebase is defined with zero ticks per second.
    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.system.machine().timebase().ticks_per_second())
            .expect("both Saturn grids have a nonzero rate")
    }
}

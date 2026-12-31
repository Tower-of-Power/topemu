// SPDX-License-Identifier: MPL-2.0
//! The saved clock of a cartridge (ADR-0069 §5).
//!
//! The session offers the clock of the last retained field or load, with the host time
//! to write beside it. A session that was not given the host time of its start
//! ([`SnesSession::keep_rtc`]) saves nothing of the clock.
use core::num::NonZeroU64;

use top_core::snes::{RtcDirtyState, RtcPersistRecord, SnesDebugExt as _, SnesExt};
use top_host_api::{
    DevicePath,
    clock::{ClockBase, ClockOrigin, ClockReading, ClockStart, ClockValue, full_year},
};
use top_time::Time;

use super::SnesSession;

/// Whole master clocks in a second. NTSC has 21 477 272.7, so the stamp is off
/// by a second after two and a half years of play.
const NTSC_HZ: NonZeroU64 = NonZeroU64::new(21_477_273).unwrap();
const PAL_HZ: NonZeroU64 = NonZeroU64::new(21_281_370).unwrap();

pub(super) const fn master_hz(pal: bool) -> NonZeroU64 {
    if pal { PAL_HZ } else { NTSC_HZ }
}

/// The clock at the end of a retained field, or after a load.
#[derive(Clone, Copy)]
struct Confirmed {
    record: RtcPersistRecord,
    dirty: RtcDirtyState,
    cut: Time,
}

#[derive(Default)]
pub(super) struct SavedRtc {
    confirmed: Option<Confirmed>,
    pending: Option<SnesRtcWrite>,
    base: Option<ClockBase>,
    origin: Option<ClockOrigin>,
    /// What the host gave at the start, for a movie.
    pub(super) start: Option<ClockStart>,
    /// A state of another session was loaded, so the base has to start anew.
    replaced: bool,
}

/// One clock to write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesRtcWrite {
    pub record: RtcPersistRecord,
    /// UTC in seconds, to write beside the record (ADR-0069 K2).
    pub stamp: u64,
    /// Goes back to [`SnesSession::confirm_rtc_flushed`].
    pub generation: u64,
}

impl SnesSession {
    /// Tell how the clock of the cartridge started, for [`Self::clock_reading`].
    pub const fn set_clock_origin(&mut self, origin: ClockOrigin) {
        self.rtc.origin = Some(origin);
    }

    /// The clock of the cartridge, for the player. `None` without one.
    #[must_use]
    pub fn clock_reading(&self) -> Option<ClockReading> {
        let system = &self.debug.system;
        if let Some((saves, cart)) = self.sgb_saves.as_ref().zip(system.snes_sgb_cart()) {
            return saves.clock.reading(cart, DevicePath::CONSOLE);
        }
        let (record, _) = system.snes_rtc_persistence()?;
        let value = record.civil().map_or(ClockValue::Date(None), |date| {
            let year = u8::try_from(date.year)
                .ok()
                .filter(|two_digits| *two_digits < 100)
                .map_or(date.year, full_year);
            let time = [date.hour, date.minute, date.second];
            ClockValue::date(year, date.month, date.day, time)
        });
        Some(ClockReading {
            path: DevicePath::CONSOLE,
            origin: self.rtc.origin,
            value,
        })
    }

    /// Save the clock of the cartridge. `utc` is the host's time at the start,
    /// in seconds.
    pub fn keep_rtc(&mut self, utc: u64) {
        self.confirm_rtc();
        self.rtc.base = self
            .rtc
            .confirmed
            .map(|clock| ClockBase::new(utc, clock.cut, clock.dirty.generation));
    }

    /// A state was loaded, so the live clock went to another cut. It is offered
    /// at once, because the session may close before its next field.
    pub(super) fn restored_rtc(&mut self, other_session: bool) {
        self.rtc.pending = None;
        self.rtc.replaced |= other_session;
        if let Some(saves) = self.sgb_saves.as_mut().filter(|_| other_session) {
            saves.clock.replaced();
        }
        self.confirm_rtc();
    }

    pub(super) fn confirm_rtc(&mut self) {
        let clock = self.debug.system.snes_rtc_persistence();
        self.rtc.confirmed = clock.map(|(record, dirty)| Confirmed {
            record,
            dirty,
            cut: self.debug.system.cut(),
        });
    }

    /// The clock of the last retained field or load, if the guest set it or changed a
    /// setting. A forced capture, at the end, also takes one that only ticked.
    /// `utc` is the host's time now. Call this between fields all the time: it
    /// also sees when the guest sets the date.
    #[must_use]
    pub fn rtc_write(&mut self, utc: u64, force: bool) -> Option<SnesRtcWrite> {
        let clock = self.rtc.confirmed?;
        let base = self.rtc.base.as_mut()?;
        let date_writes = clock.dirty.generation;
        if core::mem::take(&mut self.rtc.replaced) {
            *base = ClockBase::new(utc, clock.cut, date_writes);
        } else {
            base.follow(utc, clock.cut, date_writes);
        }
        if !clock.dirty.dirty && !force {
            return None;
        }
        let rate = master_hz(self.debug.system.snes_board().pal());
        let write = SnesRtcWrite {
            record: clock.record,
            stamp: base.stamp(utc, clock.cut, rate),
            generation: date_writes,
        };
        self.rtc.pending = Some(write);
        Some(write)
    }

    /// Acknowledge a successful durable write of the captured generation.
    pub fn confirm_rtc_flushed(&mut self, generation: u64) {
        let Some(written) = self.rtc.pending.filter(|w| w.generation == generation) else {
            return;
        };
        self.rtc.pending = None;
        let same = |record: &RtcPersistRecord, dirty: &RtcDirtyState| {
            dirty.generation == generation && record.settings() == written.record.settings()
        };
        if let Some(clock) = &mut self.rtc.confirmed
            && same(&clock.record, &clock.dirty)
        {
            clock.dirty.dirty = false;
        }
        if self
            .debug
            .system
            .snes_rtc_persistence()
            .is_some_and(|(record, dirty)| same(&record, &dirty))
        {
            self.debug.system.snes_confirm_rtc_flushed(generation);
        }
    }
}

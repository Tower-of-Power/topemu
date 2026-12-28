// SPDX-License-Identifier: MPL-2.0
//! Dreamcast console flash and docked units (ADR-0070 §2.4, §2.5 and §2.8).
//! The session confirms only retained cuts. A foreign file may replace a
//! battery's working contents without acquiring its write authority.
//! The live clock follows emulated time, including earlier power cycles.
//! Only the host supplies UTC for an ADR-0069 stamp.

use alloc::{borrow::Cow, vec::Vec};
use top_core::dc::{BatteryClock, Machine};
use top_host_api::{DevicePath, SaveId, StateContext, Time, clock::ClockBase};
use top_time::{DcTimebase, civil::CivilTime};

use super::{BootError, DcSession, VmuConfig};
use crate::save_set::{Lineage, SaveSet};

pub const FLASH: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};

#[must_use]
pub const fn memory_unit(at: DevicePath) -> SaveId {
    SaveId {
        decl: 1,
        at,
        ..FLASH
    }
}

/// The clock beside an image. The console counts seconds since 1950 and
/// cycles of its 32,768 Hz crystal. A unit counts civil seconds and DC ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Battery {
    pub seconds: u64,
    pub phase: u64,
}

impl Battery {
    #[must_use]
    pub fn console(self) -> Option<BatteryClock> {
        BatteryClock::from_battery(self.seconds.try_into().ok()?, self.phase.try_into().ok()?)
    }

    #[must_use]
    pub fn calendar(self) -> Option<CivilTime> {
        if self.phase >= DcTimebase::TICKS_PER_SECOND {
            return None;
        }
        CivilTime::new(self.seconds)
    }

    /// The VMU has no date-write counter. Compare its entire phase against
    /// the tick it would have reached with no Maple calendar write.
    fn elapsed(self, ticks: u64) -> Self {
        let hz = DcTimebase::TICKS_PER_SECOND;
        let phase = self.phase + ticks % hz;
        Self {
            seconds: (self.seconds + ticks / hz + phase / hz).min(CivilTime::MAX.seconds()),
            phase: phase % hz,
        }
    }
}

#[derive(Clone, Copy)]
struct Reading {
    value: Battery,
    writes: u64,
    cut: Time,
    base: Option<ClockBase>,
}

impl Reading {
    fn follow(&mut self, utc: u64) -> u64 {
        let base = self
            .base
            .get_or_insert_with(|| ClockBase::new(utc, self.cut, self.writes));
        base.follow(utc, self.cut, self.writes);
        base.stamp(utc, self.cut, DcSession::ticks_per_second())
    }
}

struct Medium {
    id: SaveId,
    confirmed: Reading,
    before_load: Option<Reading>,
}

#[derive(Default)]
pub(super) struct Media {
    pub set: SaveSet,
    parts: Vec<Medium>,
    previous: u64,
    persist: bool,
}

fn sample(machine: &Machine, id: SaveId) -> Option<(Cow<'_, [u8]>, Battery, u64)> {
    if id == FLASH {
        let clock = machine.board().clock;
        return Some((
            machine.saved_flash(),
            Battery {
                seconds: clock.seconds().into(),
                phase: clock.fraction().into(),
            },
            clock.date_writes().into(),
        ));
    }
    let port = id.at.port as usize;
    let slot = usize::from(id.at.sockets[0].checked_sub(1)?);
    let unit = machine.vmu(port, slot)?;
    Some((
        Cow::Borrowed(machine.vmu_flash(port, slot)?),
        Battery {
            seconds: unit.calendar().seconds(),
            phase: unit.calendar_phase(),
        },
        0,
    ))
}

impl Media {
    pub(super) fn restart(&mut self, ticks: u64) {
        self.previous = self.previous.saturating_add(ticks);
    }

    pub(super) fn confirm(&mut self, machine: &Machine, edge: u64) {
        let cut = Time::dc(self.previous.saturating_add(edge));
        for medium in &mut self.parts {
            let id = medium.id;
            let Some((bytes, value, writes)) = sample(machine, id) else {
                continue;
            };
            self.set.confirm(id, &bytes);
            let last = &mut medium.confirmed;
            let changed = if id == FLASH {
                writes != last.writes
            } else {
                last.value.elapsed(cut.edge.saturating_sub(last.cut.edge)) != value
            };
            if changed && self.persist {
                self.set.touch(id);
            }
            last.writes = if id == FLASH {
                writes
            } else {
                last.writes.wrapping_add(u64::from(changed))
            };
            last.value = value;
            last.cut = cut;
        }
    }

    pub(super) fn restored(&mut self, machine: &Machine, cut: Time, context: StateContext) {
        if context == StateContext::SameInstance {
            return;
        }
        self.previous = 0;
        for medium in &mut self.parts {
            let id = medium.id;
            let Some((bytes, value, writes)) = sample(machine, id) else {
                continue;
            };
            let attached = self.set.detached(id).is_none();
            self.set.restored_with_clock(
                id,
                &bytes,
                Lineage::Foreign,
                self.persist && medium.confirmed.value != value,
            );
            if attached && self.set.detached(id).is_some() {
                medium.before_load = Some(medium.confirmed);
            }
            medium.confirmed = Reading {
                value,
                writes,
                cut,
                base: None,
            };
        }
    }
}

impl DcSession {
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.media.set
    }

    /// Register the actual generated or loaded images before any guest write.
    pub(super) fn register_media(
        &mut self,
        units: &[VmuConfig<'_>],
        utc: Option<u64>,
    ) -> Result<(), BootError> {
        self.media.persist = utc.is_some();
        let cut = self.cut();
        let places = core::iter::once((FLASH, None)).chain(
            units
                .iter()
                .map(|unit| (memory_unit(unit.path), Some(unit.unit))),
        );
        for (id, tag) in places {
            let (bytes, value, writes) =
                sample(self.system.machine(), id).ok_or(BootError::Vmu(id.at))?;
            if let Some(tag) = tag {
                if !self.media.set.put_in(id, tag, &bytes) {
                    return Err(BootError::Vmu(id.at));
                }
            } else {
                self.media.set.add(id, &bytes);
            }
            self.media.parts.push(Medium {
                id,
                confirmed: Reading {
                    value,
                    writes,
                    cut,
                    base: utc.map(|now| ClockBase::new(now, cut, writes)),
                },
                before_load: None,
            });
        }
        Ok(())
    }

    /// Follow the latest retained cut, never a speculative one.
    pub fn follow_clocks(&mut self, utc: u64) {
        if self.media.persist {
            for medium in &mut self.media.parts {
                medium.confirmed.follow(utc);
            }
        }
    }

    /// Battery and stamp paired with the image that the store can write.
    pub fn clock_for_save(&mut self, id: SaveId, utc: u64) -> Option<(Battery, u64)> {
        if !self.media.persist {
            return None;
        }
        let medium = self.media.parts.iter_mut().find(|medium| medium.id == id)?;
        let reading = if self.media.set.detached(id).is_some() {
            medium.before_load.as_mut()?
        } else {
            &mut medium.confirmed
        };
        Some((reading.value, reading.follow(utc)))
    }
}

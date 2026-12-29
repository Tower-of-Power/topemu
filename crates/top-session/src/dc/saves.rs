// SPDX-License-Identifier: MPL-2.0
//! Dreamcast console flash and docked units (ADR-0070 §2.4, §2.5 and §2.8).
//! The session confirms only retained cuts. A foreign file may replace a
//! battery's working contents without acquiring its write authority.
//! The live clock follows emulated time, including earlier power cycles.
//! Only the host supplies UTC for an ADR-0069 stamp.

use alloc::{borrow::Cow, collections::BTreeMap, vec::Vec};
use top_core::dc::{BatteryClock, Machine, VMU_FLASH_LEN};
use top_host_api::{DevicePath, SaveId, StateContext, Time, clock::ClockBase};
use top_time::{DcTimebase, civil::CivilTime};

use super::{BootError, DcSession, VmuConfig};
use crate::save_set::{Lineage, SaveKey, SaveSet, UnitTag};

pub const FLASH: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};

/// Bytes of a deterministic VMU clock part on the shelf (`seconds` and `phase`,
/// big-endian, without any host UTC stamp; ADR-0070 U8).
pub const CLOCK_PART_LEN: usize = 16;

#[must_use]
pub const fn memory_unit(at: DevicePath) -> SaveId {
    SaveId {
        decl: 1,
        at,
        ..FLASH
    }
}

/// All eight Dreamcast controller expansion sockets in canonical order.
pub(super) fn all_sockets() -> impl Iterator<Item = DevicePath> {
    (0..4).flat_map(|port| {
        (1..=2).map(move |socket| DevicePath {
            port,
            sockets: [socket, 0, 0],
        })
    })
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

/// Packs a deterministic VMU shelf image: 128 KiB flash, optionally followed
/// by the 16-byte deterministic battery clock (`seconds`, `phase`, big-endian).
#[must_use]
pub fn pack_unit_image(flash: &[u8], clock: Option<Battery>) -> Vec<u8> {
    let extra = if clock.is_some() { CLOCK_PART_LEN } else { 0 };
    let mut bytes = Vec::with_capacity(flash.len() + extra);
    bytes.extend_from_slice(flash);
    if let Some(clock) = clock {
        bytes.extend_from_slice(&clock.seconds.to_be_bytes());
        bytes.extend_from_slice(&clock.phase.to_be_bytes());
    }
    bytes
}

/// Splits a shelved VMU image into its 128 KiB flash slice and optional
/// validated battery clock.
pub(super) fn unpack_unit_image(bytes: &[u8]) -> Option<(&[u8], Option<Battery>)> {
    if bytes.len() == VMU_FLASH_LEN {
        return Some((bytes, None));
    }
    if bytes.len() == VMU_FLASH_LEN + CLOCK_PART_LEN {
        let (flash, rest) = bytes.split_at(VMU_FLASH_LEN);
        let seconds = u64::from_be_bytes(rest[..8].try_into().ok()?);
        let phase = u64::from_be_bytes(rest[8..16].try_into().ok()?);
        let clock = Battery { seconds, phase };
        clock.calendar()?;
        return Some((flash, Some(clock)));
    }
    None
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
    confirmed: Reading,
    before_load: Option<Reading>,
    /// Clock snapshots frozen per confirmed revision so retries, post-eject
    /// flushes and early reinsertions pair each write with its own clock cut.
    revisions: BTreeMap<u64, Reading>,
}

impl Medium {
    fn new(confirmed: Reading) -> Self {
        let mut revisions = BTreeMap::new();
        revisions.insert(0, confirmed);
        Self {
            confirmed,
            before_load: None,
            revisions,
        }
    }
}

#[derive(Default)]
pub(super) struct Media {
    pub set: SaveSet,
    parts: BTreeMap<SaveKey, Medium>,
    previous: u64,
    persist: bool,
}

pub(super) fn sample(machine: &Machine, id: SaveId) -> Option<(Cow<'_, [u8]>, Battery, u64)> {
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

    pub(super) fn effective_cut(&self, edge: u64) -> Time {
        Time::dc(self.previous.saturating_add(edge))
    }

    fn confirm_key(
        &mut self,
        id: SaveId,
        key: SaveKey,
        bytes: &[u8],
        value: Battery,
        writes: u64,
        cut: Time,
    ) {
        self.set.confirm(id, bytes);
        let Some(medium) = self.parts.get_mut(&key) else {
            return;
        };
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
        if self.set.detached(key).is_none()
            && let Some(revision) = self.set.revision(key)
        {
            let pending = self.set.pending_revision(key);
            if pending == Some(revision) {
                medium.revisions.entry(revision).or_insert(medium.confirmed);
            } else {
                medium.revisions.insert(revision, medium.confirmed);
            }
            medium
                .revisions
                .retain(|&rev, _| rev == revision || pending == Some(rev));
        }
    }

    pub(super) fn confirm(&mut self, machine: &Machine, edge: u64) {
        let cut = self.effective_cut(edge);
        if self.parts.contains_key(&SaveKey::Place(FLASH))
            && let Some((bytes, value, writes)) = sample(machine, FLASH)
        {
            let bytes = bytes.into_owned();
            self.confirm_key(FLASH, SaveKey::Place(FLASH), &bytes, value, writes, cut);
        }
        for path in all_sockets() {
            let id = memory_unit(path);
            let Some(tag) = self.set.unit(id) else {
                continue;
            };
            let Some((bytes, value, writes)) = sample(machine, id) else {
                continue;
            };
            let bytes = bytes.into_owned();
            self.confirm_key(id, SaveKey::Unit(tag), &bytes, value, writes, cut);
        }
    }

    /// Confirms a unit's final flash and clock right before ejection so its
    /// last image and clock snapshot stay available until flushed (ADR-0070 U10).
    pub(super) fn confirm_unit(
        &mut self,
        id: SaveId,
        tag: UnitTag,
        bytes: &[u8],
        value: Battery,
        edge: u64,
    ) {
        let cut = self.effective_cut(edge);
        self.confirm_key(id, SaveKey::Unit(tag), bytes, value, 0, cut);
    }

    /// Registers or refreshes clock tracking for a unit docked live into `id`.
    /// Preserves any existing revision snapshots from an early reinsertion.
    pub(super) fn dock_unit(&mut self, tag: UnitTag, value: Battery, edge: u64) {
        let key = SaveKey::Unit(tag);
        let cut = self.effective_cut(edge);
        let reading = Reading {
            value,
            writes: 0,
            cut,
            base: None,
        };
        if let Some(medium) = self.parts.get_mut(&key) {
            medium.confirmed = reading;
        } else {
            self.parts.insert(key, Medium::new(reading));
        }
    }

    pub(super) fn restored(&mut self, machine: &Machine, cut: Time, context: StateContext) {
        if context == StateContext::SameInstance {
            return;
        }
        self.previous = 0;
        let mut active = Vec::new();
        if self.parts.contains_key(&SaveKey::Place(FLASH)) {
            active.push((FLASH, SaveKey::Place(FLASH)));
        }
        for path in all_sockets() {
            let id = memory_unit(path);
            if let Some(tag) = self.set.unit(id) {
                active.push((id, SaveKey::Unit(tag)));
            }
        }
        for (id, key) in active {
            let Some((bytes, value, writes)) = sample(machine, id) else {
                continue;
            };
            let Some(medium) = self.parts.get_mut(&key) else {
                continue;
            };
            let attached = self.set.detached(key).is_none();
            let clock_changed = self.persist && medium.confirmed.value != value;
            self.set
                .restored_with_clock(id, &bytes, Lineage::Foreign, clock_changed);
            if attached && self.set.detached(key).is_some() {
                medium.before_load = Some(medium.confirmed);
                if let Some(revision) = self.set.revision(key) {
                    medium.revisions.entry(revision).or_insert(medium.confirmed);
                }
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
            let key = if let Some(tag) = tag {
                if !self.media.set.put_in(id, tag, &bytes) {
                    return Err(BootError::Vmu(id.at));
                }
                SaveKey::Unit(tag)
            } else {
                self.media.set.add(id, &bytes);
                SaveKey::Place(id)
            };
            self.media.parts.insert(
                key,
                Medium::new(Reading {
                    value,
                    writes,
                    cut,
                    base: utc.map(|now| ClockBase::new(now, cut, writes)),
                }),
            );
        }
        Ok(())
    }

    /// Follow the latest retained cut for the console and docked units, never a
    /// speculative cut and never an ejected unit waiting to flush.
    pub fn follow_clocks(&mut self, utc: u64) {
        if !self.media.persist {
            return;
        }
        if let Some(medium) = self.media.parts.get_mut(&SaveKey::Place(FLASH)) {
            medium.confirmed.follow(utc);
        }
        for path in all_sockets() {
            if let Some(tag) = self.media.set.unit(memory_unit(path))
                && let Some(medium) = self.media.parts.get_mut(&SaveKey::Unit(tag))
            {
                medium.confirmed.follow(utc);
            }
        }
    }

    /// Resolves `id` to its `SaveKey` (`Place(FLASH)` or the docked unit tag).
    fn key_for_id(&self, id: SaveId) -> SaveKey {
        self.media
            .set
            .unit(id)
            .map_or(SaveKey::Place(id), SaveKey::Unit)
    }

    /// Battery and stamp paired with the image that the store can write,
    /// looked up by docked socket `SaveId`.
    pub fn clock_for_save(&mut self, id: SaveId, utc: u64) -> Option<(Battery, u64)> {
        let key = self.key_for_id(id);
        self.clock_for_save_key(key, utc)
    }

    /// Battery and stamp paired with `key`, whether docked or ejected while
    /// flushing (ADR-0070 U10).
    pub fn clock_for_save_key(&mut self, key: SaveKey, utc: u64) -> Option<(Battery, u64)> {
        if !self.media.persist {
            return None;
        }
        let medium = self.media.parts.get_mut(&key)?;
        let reading = if self.media.set.detached(key).is_some() {
            medium.before_load.as_mut()?
        } else {
            &mut medium.confirmed
        };
        Some((reading.value, reading.follow(utc)))
    }

    /// Battery and stamp paired with a specific confirmed `revision` of `key`,
    /// preserving original clock snapshots across retries, ejects, swaps and
    /// early reinsertions.
    pub fn clock_for_revision(
        &mut self,
        key: SaveKey,
        revision: u64,
        utc: u64,
    ) -> Option<(Battery, u64)> {
        if !self.media.persist {
            return None;
        }
        let medium = self.media.parts.get_mut(&key)?;
        if self.media.set.detached(key).is_some() {
            if let Some(reading) = medium.revisions.get_mut(&revision) {
                return Some((reading.value, reading.follow(utc)));
            }
            if self.media.set.revision(key) == Some(revision)
                || self.media.set.pending_revision(key) == Some(revision)
            {
                let reading = medium.before_load.as_mut()?;
                return Some((reading.value, reading.follow(utc)));
            }
            return None;
        }
        if self.media.set.pending_revision(key) == Some(revision)
            && let Some(reading) = medium.revisions.get_mut(&revision)
        {
            return Some((reading.value, reading.follow(utc)));
        }
        if self.media.set.revision(key) == Some(revision) {
            let stamp = medium.confirmed.follow(utc);
            let value = medium.confirmed.value;
            medium.revisions.insert(revision, medium.confirmed);
            return Some((value, stamp));
        }
        let reading = medium.revisions.get_mut(&revision)?;
        Some((reading.value, reading.follow(utc)))
    }

    /// Clock snapshot and optional UTC stamp of an ejected unit that is still
    /// tracked in the session, for early reinsertion (ADR-0070 U8 and U10).
    pub fn clock_for_reinsert(
        &mut self,
        unit: UnitTag,
        utc: u64,
    ) -> Option<(Battery, Option<u64>)> {
        let medium = self.media.parts.get_mut(&SaveKey::Unit(unit))?;
        let value = medium.confirmed.value;
        let stamp = self.media.persist.then(|| medium.confirmed.follow(utc));
        Some((value, stamp))
    }

    /// Updates clock tracking after *Keep these saves* re-attaches `id` at
    /// `revision` (ADR-0070 T5).
    pub fn save_kept(&mut self, id: SaveId, revision: u64) {
        let key = self.key_for_id(id);
        if let Some(medium) = self.media.parts.get_mut(&key) {
            medium.before_load = None;
            medium.revisions.insert(revision, medium.confirmed);
        }
    }

    /// Drops retired clock tracking for a unit once [`SaveSet::forget`] has
    /// released it.
    pub fn forget_unit(&mut self, unit: UnitTag) {
        let key = SaveKey::Unit(unit);
        if self.media.set.image(key).is_none() {
            self.media.parts.remove(&key);
        }
    }
}

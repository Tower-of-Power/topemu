// SPDX-License-Identifier: MPL-2.0
//! Observation identity and owned records (debug observation schema 1).
//!
//! These types are the chip-independent contract. The session owns the
//! bounded journal; the UI decodes packets outside the core. Numeric values
//! here are part of the software observation protocol.

use alloc::{
    sync::{Arc, Weak},
    vec::Vec,
};

use crate::Time;

/// Schema version carried by every packet.
pub const SCHEMA: u16 = 1;

/// Journal payload, retained and provisional together.
pub const JOURNAL_BYTES: usize = 8_388_608;

/// Complete fields kept beside the current partial field.
pub const COMPLETE_FIELDS: usize = 2;

/// Field slots: two complete fields plus the open partial field.
pub const FIELD_SLOTS: usize = COMPLETE_FIELDS + 1;

/// Native subscription ids. The Lua range is reserved and unused.
pub const CONSUMER_NATIVE_FIRST: u32 = 1;
pub const CONSUMER_NATIVE_LAST: u32 = 0x0000_FFFF;
pub const CONSUMER_LUA_FIRST: u32 = 0x4C00_0000;
pub const CONSUMER_LUA_LAST: u32 = 0x4CFF_FFFF;

pub use top_bus::observe::*;

/// Loss counters kept beside the payload. Filtering is not loss.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum LossCategory {
    Vdp = 0,
    Irq = 1,
    Audio = 2,
    Raster = 3,
    Ownership = 4,
}

impl LossCategory {
    #[must_use]
    pub const fn index(self) -> u8 {
        match self {
            Self::Vdp => 0,
            Self::Irq => 1,
            Self::Audio => 2,
            Self::Raster => 3,
            Self::Ownership => 4,
        }
    }
}

pub const LOSS_CATEGORIES: usize = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CategoryMask(u8);

impl CategoryMask {
    pub const VDP: u8 = 1 << 0;
    pub const IRQ: u8 = 1 << 1;
    pub const AUDIO: u8 = 1 << 2;
    pub const RASTER: u8 = 1 << 3;
    pub const OWNERSHIP: u8 = 1 << 4;
    pub const ALL: Self = Self(Self::DEFAULT.0 | Self::OWNERSHIP);
    /// Product default: VDP, IRQ, audio and raster. Ownership stays off.
    pub const DEFAULT: Self = Self(Self::VDP | Self::IRQ | Self::AUDIO | Self::RASTER);

    #[must_use]
    pub const fn contains(self, category: LossCategory) -> bool {
        self.0 & (1 << category.index()) != 0
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// Why a capture plan was refused. Refusal changes neither the machine nor
/// an already attached journal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionError {
    Unsupported,
    /// The payload arena could not be reserved before the run.
    Exhausted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Discontinuity {
    Reset,
    Load,
    Rewind,
    Detach,
    Plan,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CapturePlan {
    pub categories: CategoryMask,
    /// Native consumers only. An id in the reserved Lua range is refused.
    pub consumers: &'static [u32],
}

impl CapturePlan {
    pub const DEFAULT: Self = Self {
        categories: CategoryMask::DEFAULT,
        consumers: &[],
    };

    #[must_use]
    pub fn supported(self) -> bool {
        self.consumers.iter().copied().all(consumer_is_native)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservationCaps {
    pub schema: u16,
    pub sources: &'static [u16],
    pub kinds: &'static [u16],
    pub claims: &'static [&'static str],
    pub journal_bytes: usize,
    pub instruction_bytes: usize,
    pub peek_bytes: usize,
    pub complete_fields: usize,
    pub field_slots: usize,
}

pub const CAPS: ObservationCaps = ObservationCaps {
    schema: SCHEMA,
    sources: &SOURCES,
    kinds: &KINDS,
    claims: &CLAIMS,
    journal_bytes: JOURNAL_BYTES,
    instruction_bytes: CAPTURED_BYTES,
    peek_bytes: CAPTURED_BYTES,
    complete_fields: COMPLETE_FIELDS,
    field_slots: FIELD_SLOTS,
};

/// `(session, epoch, source, at, occurrence)`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventId {
    pub session: u64,
    pub epoch: u64,
    pub source: u16,
    pub at: Time,
    pub occurrence: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SuffixGap {
    /// Loss counters are lower bounds once the bounded omission arena
    /// filled; consumers must not treat them as exact (schema \u00a75).
    pub inexact: bool,
    pub dropped: u64,
    /// Earliest omitted key. Arrivals before it may still enter.
    pub boundary: Option<SemanticKey>,
    pub first: Option<SemanticKey>,
    pub last: Option<SemanticKey>,
    pub first_tick: Option<u64>,
    pub last_tick: Option<u64>,
    pub payload_cap: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObservationRecord {
    pub claim: &'static str,
    pub kind: u16,
    pub phase: Phase,
    pub source: u16,
    pub initiator: Option<u16>,
    pub receiver: Option<u16>,
    pub at: Time,
    pub key: SemanticKey,
    pub field_id: u64,
    pub context: Context,
    pub instruction: CapturedBytes,
    pub peek: CapturedBytes,
}

impl ObservationRecord {
    #[must_use]
    pub fn event_id(&self, session: u64, epoch: u64) -> EventId {
        EventId {
            session,
            epoch,
            source: self.source,
            at: self.at,
            occurrence: pack_occurrence(
                self.key.stage.tag(),
                self.key.application_order,
                self.key.slot,
                self.key.subevent,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Packet flags are independent schema bits.
pub struct PacketHeader {
    pub schema: u16,
    pub session: u64,
    pub epoch: u64,
    pub generation: u64,
    pub revision: u64,
    pub coverage_start: Time,
    pub coverage_end: Time,
    pub cut: Time,
    pub partial: bool,
    pub confirmed: bool,
    pub historical: bool,
    pub evicted: bool,
    pub unknown_before: bool,
    pub discontinuity: Option<Discontinuity>,
    pub gap: SuffixGap,
    pub category_loss: [u64; LOSS_CATEGORIES],
    pub source_loss: [u64; SOURCES.len()],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObservationPacket {
    pub header: PacketHeader,
    pub records: Vec<ObservationRecord>,
}

impl ObservationPacket {
    /// Reserve record storage, or refuse when the allocator cannot.
    ///
    /// # Errors
    /// Returns [`AdmissionError::Exhausted`] when the record buffer cannot be reserved.
    pub fn try_reserved(records: usize) -> Result<Self, AdmissionError> {
        let mut packet = Self::reserved(0);
        if packet.records.try_reserve_exact(records).is_err() {
            return Err(AdmissionError::Exhausted);
        }
        Ok(packet)
    }

    #[must_use]
    pub fn reserved(records: usize) -> Self {
        Self {
            header: PacketHeader {
                schema: SCHEMA,
                session: 0,
                epoch: 0,
                generation: 0,
                revision: 0,
                coverage_start: Time::md(0),
                coverage_end: Time::md(0),
                cut: Time::md(0),
                partial: true,
                confirmed: false,
                historical: false,
                evicted: false,
                unknown_before: false,
                discontinuity: None,
                gap: SuffixGap::default(),
                category_loss: [0; LOSS_CATEGORIES],
                source_loss: [0; SOURCES.len()],
            },
            records: Vec::with_capacity(records),
        }
    }

    pub fn copy_from(&mut self, other: &Self) {
        self.header = other.header;
        self.records.clear();
        self.records.extend_from_slice(&other.records);
    }

    /// Revisions the consumer did not observe. Zero when `last_seen` is the
    /// previous revision, or when nothing has been published.
    #[must_use]
    pub fn skipped_revisions(&self, last_seen: u64) -> u64 {
        self.header
            .revision
            .saturating_sub(last_seen.saturating_add(1))
    }
}

/// Latest packet and one frozen selection: two owned buffers, so the
/// journal plus both handoff copies stay inside the 24 MiB combined cap
/// (schema \u00a75). Publication reuses the latest buffer in place; the lock
/// that shares it with the UI lives in the runtime and only swaps buffers.
#[derive(Clone, Debug)]
pub struct ObservationMailbox {
    latest: Option<ObservationPacket>,
    frozen: Option<Arc<ObservationPacket>>,
}

impl ObservationMailbox {
    #[must_use]
    pub fn with_capacity(records: usize) -> Self {
        Self {
            latest: Some(ObservationPacket::reserved(records)),
            frozen: Some(Arc::new(ObservationPacket::reserved(records))),
        }
    }

    /// Reserve both handoff buffers, or refuse without keeping a partial mailbox.
    ///
    /// # Errors
    /// Returns [`AdmissionError::Exhausted`] when any buffer cannot be reserved.
    pub fn try_with_capacity(records: usize) -> Result<Self, AdmissionError> {
        Ok(Self {
            latest: Some(ObservationPacket::try_reserved(records)?),
            frozen: Some(Arc::new(ObservationPacket::try_reserved(records)?)),
        })
    }

    /// The buffer the next publication fills in place.
    pub fn latest_mut(&mut self) -> Option<&mut ObservationPacket> {
        self.latest.as_mut()
    }

    /// Swap the latest packet into a caller-owned recycled buffer. The
    /// caller decodes the packet it now owns; the mailbox keeps the
    /// recycled buffer as the next publication target. No copy is made.
    pub fn take_latest_into(&mut self, recycled: &mut ObservationPacket) {
        if let Some(latest) = &mut self.latest {
            core::mem::swap(latest, recycled);
            latest.records.clear();
            latest.header.revision = 0;
        }
    }

    /// Lend the desktop the frozen buffer for one paint pass. A weak ticket
    /// between paints lets the producer recycle it without waiting or copying.
    /// Keep a newer publication pending while a paint owns the older one.
    pub fn reader_packet(
        &mut self,
        epoch: u64,
        generation: u64,
    ) -> Option<Weak<ObservationPacket>> {
        let latest = self.latest.as_mut()?;
        if latest.header.revision > 0 {
            self.frozen = Some(match Arc::try_unwrap(self.frozen.take()?) {
                Ok(mut recycled) => {
                    core::mem::swap(latest, &mut recycled);
                    latest.header.revision = 0;
                    latest.records.clear();
                    Arc::new(recycled)
                }
                Err(painting) => painting,
            });
        }
        let frozen = self.frozen.as_ref()?;
        let h = &frozen.header;
        (h.epoch == epoch && h.generation == generation && h.revision > 0 && !h.historical)
            .then(|| Arc::downgrade(frozen))
    }

    pub fn freeze(&mut self) {
        let Some(latest) = &self.latest else {
            return;
        };
        let Some(frozen) = &mut self.frozen else {
            return;
        };
        let frozen = Arc::make_mut(frozen);
        frozen.copy_from(latest);
        frozen.header.historical = true;
    }

    #[must_use]
    pub fn latest(&self) -> Option<&ObservationPacket> {
        self.latest.as_ref()
    }

    #[must_use]
    pub fn frozen(&self) -> Option<&ObservationPacket> {
        self.frozen.as_deref()
    }

    /// Preserve a frozen selection when replacing a journal's reservation.
    /// Keep a buffer large enough for future freezes at the new capacity.
    pub fn inherit_frozen(&mut self, previous: &mut Self) {
        if let (Some(dst), Some(src)) = (&mut self.frozen, &mut previous.frozen)
            && src.header.historical
        {
            if src.records.capacity() >= dst.records.capacity() {
                core::mem::swap(dst, src);
            } else {
                Arc::make_mut(dst).copy_from(src);
            }
        }
    }

    /// Label an already frozen selection historical. Does not replace its records.
    pub fn mark_historical(&mut self) {
        // A live desktop reader checks its epoch when acquiring the packet.
        // Leave that immutable packet alone, even during a simultaneous paint.
        if let Some(frozen) = self.frozen.as_mut().and_then(Arc::get_mut)
            && frozen.header.revision > 0
        {
            frozen.header.historical = true;
        }
    }

    /// Drop the published latest packet so a new epoch is not still "current".
    pub fn clear_latest(&mut self) {
        let Some(latest) = &mut self.latest else {
            return;
        };
        latest.records.clear();
        latest.header.revision = 0;
        latest.header.historical = false;
        latest.header.discontinuity = None;
    }
}

#[must_use]
pub const fn consumer_is_native(id: u32) -> bool {
    id >= CONSUMER_NATIVE_FIRST && id <= CONSUMER_NATIVE_LAST
}

#[must_use]
pub const fn consumer_is_lua(id: u32) -> bool {
    id >= CONSUMER_LUA_FIRST && id <= CONSUMER_LUA_LAST
}

/// `rank(master, reverse_priority)` from the MD scheduler: `master` normally,
/// `u8::MAX - master` when reversed. Not the scheduler's loop index.
#[must_use]
pub const fn application_order(master: u8, reverse_priority: bool) -> u8 {
    if reverse_priority {
        u8::MAX - master
    } else {
        master
    }
}

/// Kind-specific slot for a first event that is not one of the named line slots.
#[must_use]
pub const fn slot_for_kind(kind: u16) -> u16 {
    0x0100 + kind
}

#[must_use]
pub fn category_of(kind: u16) -> Option<LossCategory> {
    Some(match kind {
        KIND_VDP_DATA | KIND_VDP_CONTROL | KIND_PBC_VDP_SLOT => LossCategory::Vdp,
        KIND_IRQ_PENDING | KIND_IRQ_LINE | KIND_IRQ_ACK | KIND_IRQ_ACCEPT | KIND_HANDLER_ENTRY => {
            LossCategory::Irq
        }
        KIND_YM_PORT | KIND_PSG_PORT => LossCategory::Audio,
        KIND_LINE_START | KIND_VBLANK_START => LossCategory::Raster,
        KIND_Z80_BUS_REQUEST | KIND_Z80_BUS_GRANT => LossCategory::Ownership,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_lease_recycles_after_release_and_rejects_an_old_epoch() {
        let mut mailbox = ObservationMailbox::with_capacity(8);
        let latest = mailbox.latest_mut().unwrap();
        latest.header.epoch = 1;
        latest.header.revision = 1;
        let first = mailbox.reader_packet(1, 0).unwrap();
        let painting = first.upgrade().unwrap();
        let next = mailbox.latest_mut().unwrap();
        next.header.epoch = 2;
        next.header.revision = 1;
        assert!(mailbox.reader_packet(2, 0).is_none());
        assert_eq!(painting.header.epoch, 1);
        drop(painting);
        let next = mailbox.reader_packet(2, 0).unwrap().upgrade().unwrap();
        assert_eq!(next.header.epoch, 2);
        assert!(first.upgrade().is_none());
        assert_eq!(mailbox.latest().unwrap().records.capacity(), 8);
    }

    #[test]
    fn occurrence_packs_stage_order_slot_and_subevent() {
        let packed = pack_occurrence(Stage::DeviceChange.tag(), 0, SLOT_IPL, 0);
        assert_eq!(
            unpack_occurrence(packed),
            (Stage::DeviceChange.tag(), 0, SLOT_IPL, 0)
        );
        let z80 = pack_occurrence(Stage::DeviceChange.tag(), 0, SLOT_Z80_INT, 0);
        assert_ne!(packed, z80);
        assert_eq!(unpack_occurrence(z80).2, SLOT_Z80_INT);
    }

    #[test]
    fn application_order_matches_the_rank_bytes() {
        assert_eq!(application_order(0, false), 0);
        assert_eq!(application_order(1, false), 1);
        assert_eq!(application_order(0, true), 255);
        assert_eq!(application_order(1, true), 254);
        assert_eq!(application_order(2, true), 253);
    }

    #[test]
    fn lua_consumer_ids_are_reserved_and_not_native() {
        assert!(consumer_is_lua(CONSUMER_LUA_FIRST));
        assert!(consumer_is_lua(CONSUMER_LUA_LAST));
        assert!(!consumer_is_native(CONSUMER_LUA_FIRST));
        assert!(consumer_is_native(CONSUMER_NATIVE_FIRST));
        assert!(!consumer_is_native(0));
        assert!(
            !CapturePlan {
                categories: CategoryMask::DEFAULT,
                consumers: &[CONSUMER_LUA_FIRST],
            }
            .supported()
        );
        assert!(CapturePlan::DEFAULT.supported());
    }

    #[test]
    fn instruction_prefix_stops_at_32_bytes() {
        let long = [0xAB; 40];
        let captured = CapturedBytes::prefix(&long);
        assert_eq!(captured.tag, ByteTag::Truncated);
        assert_eq!(captured.view().len(), CAPTURED_BYTES);
        assert_eq!(CapturedBytes::prefix(&[1, 2]).view(), &[1, 2]);
    }

    #[test]
    fn semantic_key_orders_time_then_stage_then_slot() {
        let earlier = SemanticKey {
            domain: 0,
            edge: 10,
            stage: Stage::DeviceChange,
            application_order: 0,
            source: SOURCE_VDP,
            slot: SLOT_IPL,
            subevent: 0,
        };
        let later_slot = SemanticKey {
            slot: SLOT_Z80_INT,
            ..earlier
        };
        let later_time = SemanticKey {
            edge: 11,
            slot: SLOT_IPL,
            ..earlier
        };
        assert!(earlier < later_slot);
        assert!(later_slot < later_time);
    }
}

#[cfg(test)]
mod domain_tests {
    use super::*;
    use crate::DomainId;

    #[test]
    fn public_time_preserves_each_wire_domain() {
        for (tag, domain) in [
            DomainId::Md,
            DomainId::Cd,
            DomainId::Drive,
            DomainId::Ngcd,
            DomainId::Ngp,
            DomainId::NgMvs,
            DomainId::NgAes,
            DomainId::Gb,
            DomainId::Tdo,
            DomainId::Lynx,
            DomainId::SnesMaster,
            DomainId::SnesApu,
            DomainId::Nes,
            DomainId::Pce,
            DomainId::Gba,
            DomainId::Jag,
            DomainId::Pcfx,
            DomainId::A7800,
            DomainId::Odyssey2,
        ]
        .into_iter()
        .enumerate()
        .chain([
            (20, DomainId::Psx),
            (21, DomainId::Cdi),
            (22, DomainId::Saturn),
            (23, DomainId::Dc),
            (24, DomainId::Cd32),
            (25, DomainId::N64),
            (26, DomainId::Pippin),
            (27, DomainId::Marty),
            (28, DomainId::Arcade),
            (29, DomainId::HyperScan),
            (30, DomainId::Zeebo),
            (31, DomainId::Ngage),
        ]) {
            let time = Time { domain, edge: 142 };
            let encoded = domain_tag(time.domain);
            assert_eq!(usize::from(encoded), tag);
            let restored = Time {
                domain: domain_from_u8(encoded).unwrap(),
                edge: time.edge,
            };
            assert_eq!(restored, time);
        }
        assert_eq!(domain_tag(DomainId::Gamecom), 19);
        assert_eq!(domain_from_u8(19), Some(DomainId::Gamecom));
        for tag in 32..=255 {
            assert_eq!(domain_from_u8(tag), None);
        }
    }
}

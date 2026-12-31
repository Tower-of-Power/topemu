// SPDX-License-Identifier: MPL-2.0
//! Session-boundary persistence API for Neo Geo AES and MVS (ADR-0021 "Durable
//! storage", plan D9).
//!
//! Bridges [`crate::neogeo_persist`] with `top_core::System<NeoGeo>`:
//!
//! - Resolves a store load into [`CabinetBoot`], [`CardBoot`] and an
//!   [`RtcSeed`]. The host owns the clock: the [`ClockChoice`] of [`open`] and
//!   the `utc` of [`NeoGeoSaves::confirm`] are the only times that enter, and
//!   the machine never sees them.
//! - Keeps the clock of the cabinet (ADR-0069). The anchor is the stamp of K2: a
//!   paused session is made up for at the next start, and a guest that sets its
//!   date begins a new count and makes the cabinet dirty. A session with a fixed
//!   date leaves the clock and the anchor as they were. A cabinet that had none
//!   gets the anchor 0, which says that no clock was saved.
//! - Surfaces [`BiosChangeNotice`] when an MVS cabinet was last run with a
//!   different BIOS and applies the declared [`BiosChangePolicy`].
//! - Manages multiple memory cards as user objects (insert, eject, swap,
//!   write-protect, export).
//! - Feeds [`Writer`] from confirmed cuts only, never from live cursors or
//!   speculative run-ahead frames.
use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use core::num::NonZeroU64;
use top_core::neogeo::prelude::*;
use top_core::{
    SubmitError, System, Time,
    neogeo::{
        Board, CART_RAM_8K_BYTES, CabinetBoot, CardBoot, CartRamBoot, Fit, Input, NeoGeo,
        board::MEMCARD_BYTES,
        rtc::{Calendar, Upd4990a},
    },
};
use top_host_api::clock::{
    CivilTime, ClockBase, ClockChoice, ClockOrigin, ClockSource, ClockStart, resolve,
};

use crate::neogeo_persist::{
    BiosChangeNotice, BiosChangePolicy, CabinetBody, CabinetId, Capture, CardBody, CardId,
    CartRamBody, CartRamKey, Confirm, DurableBaseline, Expected, FormatError, Job, Lineage, Loaded,
    Notice, Outcome, Warning, Writer,
};

/// The role of the cabinet's clock in the start record (ADR-0070 M1).
const CLOCK_ROLE: &str = "console";

/// The fixed date of the clock option: Thursday, 2026-01-01.
pub const FIXED_CLOCK: ClockChoice = ClockChoice::Fixed(FIXED_DATE);
const FIXED_DATE: CivilTime = match CivilTime::new(1_767_225_600) {
    Some(date) => date,
    None => panic!("in range"),
};

/// How the calendar chip of a session starts: the start record of ADR-0069 for
/// its one clock, and the chip that came of it. A movie carries both.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RtcSeed {
    /// Where the date came from. It decides the claims (ADR-0069 I2) and enters
    /// no machine identity.
    pub source: ClockSource,
    /// The date of the start record. A saved clock that ran on does not take it.
    pub now: CivilTime,
    /// The seconds a saved clock was away. `None` if the cabinet had none.
    pub away: Option<u64>,
    pub start_calendar: Calendar,
    pub phase_ticks: u32,
    pub applied_off_seconds: u64,
    pub rtc: Upd4990a,
}

impl RtcSeed {
    /// The start of a cabinet that has no saved clock.
    #[must_use]
    pub fn new(clock: ClockChoice) -> Self {
        Self::resolve(clock, None).0
    }

    /// `kept` is the saved chip with its stamp.
    fn resolve(clock: ClockChoice, kept: Option<(u64, Upd4990a)>) -> (Self, ClockOrigin) {
        // The stamp 0 says that no clock was saved.
        let row = kept
            .filter(|(stamp, _)| *stamp != 0)
            .map(|(stamp, _)| (CLOCK_ROLE, Some(stamp)));
        let Ok((start, notices)) = resolve(clock, row.as_slice()) else {
            unreachable!("there is one role")
        };
        let mut rtc = kept.map_or_else(Upd4990a::inert, |(_, rtc)| rtc);
        let origin = ClockOrigin::of(&start, &notices, CLOCK_ROLE);
        match (start.source, origin.away) {
            (ClockSource::Host, Some(away)) => rtc.advance_off_seconds(away),
            _ => rtc.set_date(Calendar::new(start.now)),
        }
        (Self::from_start(&start, rtc), origin)
    }

    /// The start that `start` describes, with the chip as it stood then.
    #[must_use]
    pub fn from_start(start: &ClockStart, rtc: Upd4990a) -> Self {
        let away = start.away(CLOCK_ROLE);
        Self {
            source: start.source,
            now: start.now,
            away,
            start_calendar: rtc.calendar(),
            phase_ticks: rtc.phase_ticks(),
            applied_off_seconds: away.unwrap_or(0),
            rtc,
        }
    }

    /// The start record of this clock.
    #[must_use]
    pub fn start(&self) -> ClockStart {
        let away = self.away.map(|seconds| (CLOCK_ROLE.into(), seconds));
        ClockStart {
            source: self.source,
            now: self.now,
            away: away.into_iter().collect(),
        }
    }
}

/// What a session writes of the clock.
#[derive(Clone, Copy, Debug)]
enum SavedClock {
    /// The date is fixed: what the cabinet had.
    Kept {
        anchor: u64,
        rtc: [u8; Upd4990a::BATTERY_LEN],
    },
    /// The running clock. The base of an entered date is set when the host gives
    /// its time first, which is at the start.
    Runs(Option<ClockBase>),
}

impl SavedClock {
    fn new(clock: ClockChoice, retained: Option<&CabinetBody>) -> Self {
        match clock {
            ClockChoice::Fixed(_) => {
                let (anchor, rtc) = retained.map_or_else(
                    || (0, Upd4990a::inert().to_battery_bytes(0)),
                    |cabinet| (cabinet.anchor, cabinet.rtc),
                );
                Self::Kept { anchor, rtc }
            }
            ClockChoice::Host(host) => {
                Self::Runs(Some(ClockBase::new(host.utc, Time::ng_mvs(0), 0)))
            }
            ClockChoice::Entered(_) => Self::Runs(None),
        }
    }
}

/// Why a loaded store could not be opened for a Neo Geo session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenError {
    /// The cabinet member is corrupt or invalid.
    CabinetFormat(FormatError),
    /// The loaded cabinet member belongs to a different [`CabinetId`].
    CabinetIdMismatch,
    /// A cabinet id or cabinet member was supplied for an AES console.
    CabinetOnAes,
    /// An MVS cabinet requires a host-assigned [`CabinetId`].
    MissingCabinetId,
    /// The card member is corrupt or invalid.
    CardFormat(FormatError),
    /// The loaded card member belongs to a different [`CardId`].
    CardIdMismatch,
    /// A cartridge battery RAM member is corrupt or invalid.
    CartRamFormat(FormatError),
    /// A cartridge battery RAM member does not match its manifest key.
    CartRamKeyMismatch,
    /// A sealed member claims a generation newer than the manifest head.
    Generation,
    /// [`BiosChangePolicy::NewCabinet`] reused the existing cabinet's id.
    NewCabinetSameId,
}

/// Boot inputs and confirmed writer returned by [`open`].
///
/// For cartridges with battery-backed RAM (S-NG-PROT R6), derive `CartRamKey`
/// from the recipe id and `System::neogeo_region_digests()` after loading the
/// normalized regions, then pass the same [`Loaded`] snapshot to
/// [`cart_ram_boot`] and boot via `System::neogeo_boot_with_cart_ram`.
pub struct NeoGeoStart {
    pub cabinet: CabinetBoot,
    pub card: CardBoot,
    /// `Some` on MVS, `None` on AES.
    pub rtc_seed: Option<RtcSeed>,
    /// Present when an MVS cabinet was last run under a different BIOS.
    pub bios_change: Option<BiosChangeNotice>,
    pub saves: NeoGeoSaves,
    pub warnings: Vec<Warning>,
}

/// Input bundle for [`open`], keeping the call site readable for `top-session`.
pub struct OpenRequest<'a> {
    pub board: Board,
    pub bios_sha256: [u8; 32],
    pub cabinet_id: Option<CabinetId>,
    pub card_id: Option<CardId>,
    pub loaded: &'a Loaded,
    /// Where the calendar of an MVS starts. The AES has none.
    pub clock: ClockChoice,
    pub bios_policy: BiosChangePolicy,
    pub fit: Fit,
    pub dips: u8,
}

fn decode_card(
    bytes: &[u8],
    expected_id: CardId,
    expected_head: u64,
) -> Result<CardBody, OpenError> {
    let (body, generation) = CardBody::open(bytes).map_err(OpenError::CardFormat)?;
    if body.id != expected_id {
        return Err(OpenError::CardIdMismatch);
    }
    if generation > expected_head {
        return Err(OpenError::Generation);
    }
    Ok(body)
}

/// Decode a cartridge battery RAM image from `loaded` into a [`CartRamBoot`]
/// ready for `System::neogeo_boot_with_cart_ram` (S-NG-PROT R6, plan D9).
///
/// Returns [`CartRamBoot::default`] when the store holds no image for `key`.
///
/// # Errors
/// Returns [`OpenError::CartRamFormat`] if the member is corrupt or not
/// [`CART_RAM_8K_BYTES`] bytes long, [`OpenError::CartRamKeyMismatch`] if the
/// sealed key differs from `key`, or [`OpenError::Generation`] if the sealed
/// generation exceeds the manifest head.
pub fn cart_ram_boot(loaded: &Loaded, key: CartRamKey) -> Result<CartRamBoot, OpenError> {
    let Some(bytes) = loaded.cart_rams.get(&key) else {
        return Ok(CartRamBoot::default());
    };
    let head = loaded.expected.cart_ram_head(&key);
    let (ram, generation) = CartRamBody::open(bytes).map_err(OpenError::CartRamFormat)?;
    if ram.key != key {
        return Err(OpenError::CartRamKeyMismatch);
    }
    if generation > head {
        return Err(OpenError::Generation);
    }
    if ram.bytes.len() != CART_RAM_8K_BYTES {
        return Err(OpenError::CartRamFormat(FormatError::Length));
    }
    Ok(CartRamBoot {
        image: Some(ram.bytes.into_boxed_slice()),
    })
}

/// Turn a store load into boot inputs and a confirmed-only writer.
///
/// # Errors
/// Returns [`OpenError`] if any member is corrupt, mismatched, claims a newer
/// generation than the manifest head, or violates AES/MVS cabinet rules.
#[allow(clippy::too_many_lines)] // Keep the cabinet and card opening steps in transaction order.
pub fn open(req: &OpenRequest<'_>) -> Result<NeoGeoStart, OpenError> {
    let mut expected = Expected {
        cabinet: None,
        cards: req.loaded.expected.cards.clone(),
        cart_rams: req.loaded.expected.cart_rams.clone(),
    };
    let mut baseline_cabinet = None;
    let mut bios_change = None;

    let (active_cabinet_id, cabinet_boot, rtc_seed, clock_origin, saved_clock) = match req.board {
        Board::Aes => {
            if req.cabinet_id.is_some() || req.loaded.cabinet.is_some() {
                return Err(OpenError::CabinetOnAes);
            }
            (
                None,
                CabinetBoot::default(),
                None,
                None,
                SavedClock::Runs(None),
            )
        }
        Board::Mvs => {
            let requested_id = req.cabinet_id.ok_or(OpenError::MissingCabinetId)?;
            let expected_head = req.loaded.expected.cabinet.map_or(0, |(_, head)| head);
            let stored = req
                .loaded
                .cabinet
                .as_deref()
                .map(|bytes| {
                    let (body, generation) =
                        CabinetBody::open(bytes).map_err(OpenError::CabinetFormat)?;
                    if body.id != requested_id {
                        return Err(OpenError::CabinetIdMismatch);
                    }
                    if generation > expected_head {
                        return Err(OpenError::Generation);
                    }
                    Ok(body)
                })
                .transpose()?;

            let (active_id, retained, exp_cab) = match stored {
                None => (requested_id, None, Some((requested_id, expected_head))),
                Some(body) if body.bios_sha256 == req.bios_sha256 => {
                    baseline_cabinet = Some(body.clone());
                    (
                        requested_id,
                        Some(body),
                        Some((requested_id, expected_head)),
                    )
                }
                Some(body) => {
                    bios_change = Some(BiosChangeNotice {
                        cabinet_id: body.id,
                        previous_bios_sha256: body.bios_sha256,
                        current_bios_sha256: req.bios_sha256,
                    });
                    match req.bios_policy {
                        BiosChangePolicy::Keep => {
                            baseline_cabinet = Some(body.clone());
                            (body.id, Some(body), Some((requested_id, expected_head)))
                        }
                        BiosChangePolicy::FreshGeneration => {
                            // Keep expected head so the new zeroed image writes
                            // the next generation while the old one stays recoverable.
                            // `retained` is `None`, so its clock starts anew too.
                            (body.id, None, Some((requested_id, expected_head)))
                        }
                        BiosChangePolicy::NewCabinet(new_id) => {
                            if new_id == body.id {
                                return Err(OpenError::NewCabinetSameId);
                            }
                            (new_id, None, Some((new_id, 0)))
                        }
                    }
                }
            };
            expected.cabinet = exp_cab;
            let saved_clock = SavedClock::new(req.clock, retained.as_ref());
            let kept = retained.as_ref().and_then(|cabinet| {
                Some((cabinet.anchor, Upd4990a::from_battery_bytes(&cabinet.rtc)?))
            });
            let (seed, origin) = RtcSeed::resolve(req.clock, kept);
            let backup = retained.map(|cab| cab.backup);
            let boot = CabinetBoot {
                fit: req.fit,
                dips: req.dips,
                rtc: seed.rtc,
                backup,
            };
            (Some(active_id), boot, Some(seed), Some(origin), saved_clock)
        }
    };

    let mut baseline_cards = BTreeMap::new();
    let card_boot = match (req.card_id, req.loaded.card.as_deref()) {
        (None, Some(_)) => return Err(OpenError::CardIdMismatch),
        (None, None) => CardBoot {
            inserted: false,
            write_protected: false,
            image: None,
        },
        (Some(id), None) => {
            expected.cards.entry(id).or_insert(0);
            CardBoot {
                inserted: true,
                write_protected: false,
                image: None,
            }
        }
        (Some(id), Some(bytes)) => {
            let head = req.loaded.expected.card_head(&id);
            let card = decode_card(bytes, id, head)?;
            expected.cards.insert(id, head);
            let boot = CardBoot {
                inserted: true,
                write_protected: card.write_protected,
                image: Some(Box::from(card.bytes)),
            };
            baseline_cards.insert(id, card);
            boot
        }
    };

    let mut baseline_cart_rams = BTreeMap::new();
    for (key, bytes) in &req.loaded.cart_rams {
        let head = req.loaded.expected.cart_ram_head(key);
        let (ram, generation) = CartRamBody::open(bytes).map_err(OpenError::CartRamFormat)?;
        if ram.key != *key {
            return Err(OpenError::CartRamKeyMismatch);
        }
        if generation > head {
            return Err(OpenError::Generation);
        }
        expected.cart_rams.insert(*key, head);
        baseline_cart_rams.insert(*key, ram);
    }

    let baseline = DurableBaseline {
        cabinet: baseline_cabinet,
        cards: baseline_cards,
        cart_rams: baseline_cart_rams,
    };
    let mut writer = Writer::new(expected, baseline);
    if active_cabinet_id.is_some() && matches!(req.clock, ClockChoice::Entered(_)) {
        writer.touch_cabinet();
    }
    Ok(NeoGeoStart {
        cabinet: cabinet_boot,
        card: card_boot,
        rtc_seed,
        bios_change,
        saves: NeoGeoSaves {
            board: req.board,
            cabinet_id: active_cabinet_id,
            bios_sha256: req.bios_sha256,
            active_card: req.card_id,
            clock: saved_clock,
            origin: clock_origin,
            date_writes: 0,
            writer,
        },
        warnings: req.loaded.warnings.clone(),
    })
}

/// A card of the store on its way into the slot
/// ([`NeoGeoSaves::stage_card`]).
#[derive(Clone, Debug)]
pub struct StagedCard {
    /// The image and the write-protect tab to put in.
    pub card: CardBody,
    decoded: Option<CardBody>,
    expected_head: u64,
}

/// Confirmed-only persistence controller for one Neo Geo session.
///
/// Designed to be owned by `NeoGeoSession` (F-NG-SESSION #897) or driven
/// directly by hosts and integration tests.
pub struct NeoGeoSaves {
    board: Board,
    cabinet_id: Option<CabinetId>,
    bios_sha256: [u8; 32],
    active_card: Option<CardId>,
    clock: SavedClock,
    origin: Option<ClockOrigin>,
    /// The chip's count at the last look.
    date_writes: u64,
    writer: Writer,
}

impl NeoGeoSaves {
    /// Access the underlying generation-checked writer (e.g. to call `pump`).
    pub fn writer(&mut self) -> &mut Writer {
        &mut self.writer
    }

    /// How the clock of the cabinet started. `None` on a board without one.
    #[must_use]
    pub const fn clock_origin(&self) -> Option<ClockOrigin> {
        self.origin
    }

    #[must_use]
    pub const fn board(&self) -> Board {
        self.board
    }

    #[must_use]
    pub const fn cabinet_id(&self) -> Option<CabinetId> {
        self.cabinet_id
    }

    #[must_use]
    pub const fn active_card(&self) -> Option<CardId> {
        self.active_card
    }

    #[must_use]
    pub const fn expected(&self) -> &Expected {
        self.writer.expected()
    }

    #[must_use]
    pub const fn detached(&self) -> bool {
        self.writer.detached()
    }

    pub fn take_notice(&mut self) -> Option<Notice> {
        self.writer.take_notice()
    }

    /// Compare the calendar of `system` with the host at `utc`, in seconds since
    /// the Unix epoch, or 0 if it is not known yet. [`Self::confirm`] does this;
    /// call it after each restore.
    pub fn follow_clock(&mut self, system: &System<NeoGeo>, utc: u64) {
        let (SavedClock::Runs(base), Some(rtc)) = (&mut self.clock, system.neogeo_rtc()) else {
            return;
        };
        if utc == 0 {
            return;
        }
        let (cut, date_writes) = (system.cut(), rtc.date_writes());
        if let Some(base) = base {
            base.follow(utc, cut, date_writes);
        } else {
            *base = Some(ClockBase::new(utc, cut, date_writes));
        }
        // A date that was set is worth a write; one that ticks is not (K4).
        if date_writes != self.date_writes {
            self.date_writes = date_writes;
            self.writer.touch_cabinet();
        }
    }

    /// The anchor and the battery bytes to save with the cut of `system`.
    fn clock_at(
        &self,
        system: &System<NeoGeo>,
        rtc: &Upd4990a,
        utc: u64,
    ) -> (u64, [u8; Upd4990a::BATTERY_LEN]) {
        match self.clock {
            SavedClock::Kept { anchor, rtc } => (anchor, rtc),
            SavedClock::Runs(base) => {
                let cut = system.cut();
                let rate = NonZeroU64::new(system.neogeo_grid().ticks_per_second())
                    .expect("nonzero Neo Geo tick rate");
                let anchor = base.map_or(utc, |base| base.stamp(utc, cut, rate));
                (anchor, rtc.to_battery_bytes(cut.edge))
            }
        }
    }

    /// Capture dirty cabinet and active card bytes at a confirmed cut. `utc` is
    /// the host's time now, in seconds since the Unix epoch.
    ///
    /// Never call this on a live cursor or during speculative run-ahead.
    pub fn confirm(&mut self, system: &System<NeoGeo>, utc: u64) -> Confirm {
        self.confirm_with_cart_rams(system, utc, &[])
    }

    /// As [`Self::confirm`], also capturing the fitted slot-0 cartridge battery
    /// RAM under `key` when the machine carries one (S-NG-PROT R6, plan D9).
    pub fn confirm_cart_ram(
        &mut self,
        system: &System<NeoGeo>,
        utc: u64,
        key: CartRamKey,
    ) -> Confirm {
        if let Some(bytes) = system.neogeo_cart_ram() {
            let body = CartRamBody {
                key,
                bytes: bytes.to_vec(),
            };
            self.confirm_with_cart_rams(system, utc, &[body])
        } else {
            self.confirm(system, utc)
        }
    }

    /// As [`Self::confirm`], also capturing any battery-backed cartridge RAM
    /// images fitted to the cabinet (S-NG-PROT R6).
    pub fn confirm_with_cart_rams(
        &mut self,
        system: &System<NeoGeo>,
        utc: u64,
        cart_rams: &[CartRamBody],
    ) -> Confirm {
        let cut = system.cut().edge;
        if !self.writer.wants(cut) {
            return if self.writer.detached() {
                Confirm::Skipped(crate::neogeo_persist::Skipped::Detached)
            } else {
                Confirm::Skipped(crate::neogeo_persist::Skipped::Stale)
            };
        }
        self.follow_clock(system, utc);
        let capture = self.capture(system, utc, cart_rams);
        self.writer.confirm(cut, capture)
    }

    /// Capture the restored images right after a rewind inside one launch,
    /// replacing any queued future images while staying attached.
    pub fn confirm_restored(&mut self, system: &System<NeoGeo>, utc: u64) -> Confirm {
        if self.writer.detached() {
            return Confirm::Skipped(crate::neogeo_persist::Skipped::Detached);
        }
        self.follow_clock(system, utc);
        let cut = system.cut().edge;
        let capture = self.capture(system, utc, &[]);
        self.writer.confirm_restored(cut, capture)
    }

    fn capture(&self, system: &System<NeoGeo>, utc: u64, cart_rams: &[CartRamBody]) -> Capture {
        let cabinet = if let (Some(id), Some(backup), Some(rtc)) =
            (self.cabinet_id, system.neogeo_backup(), system.neogeo_rtc())
        {
            let (anchor, rtc) = self.clock_at(system, &rtc, utc);
            Some(CabinetBody {
                id,
                bios_sha256: self.bios_sha256,
                anchor,
                rtc,
                backup: Box::from(backup),
            })
        } else {
            None
        };
        let card = self.active_card.and_then(|id| {
            let bytes: [u8; MEMCARD_BYTES] = system.neogeo_card_bytes().try_into().ok()?;
            Some(CardBody {
                id,
                write_protected: system.neogeo_card().write_protected(),
                bytes,
            })
        });
        Capture {
            cabinet,
            card,
            cart_rams: cart_rams.to_vec(),
        }
    }

    /// Offer the next dirty transaction (or re-offer the in-flight job on retry).
    pub fn offer(&mut self) -> Option<&Job> {
        self.writer.next_job()
    }

    /// Acknowledge an offered job outcome.
    pub fn acknowledge(&mut self, id: u64, outcome: Outcome) -> bool {
        self.writer.complete(id, outcome)
    }

    /// Notify the writer of a savestate restore.
    ///
    /// A [`Lineage::Foreign`] restore detaches every key permanently; a
    /// [`Lineage::Retained`] rollback discards speculation and keeps confirmation.
    pub fn restore(&mut self, lineage: Lineage) {
        self.writer.restore(lineage);
    }

    /// Permanently detach every durable key in this session.
    pub fn detach(&mut self) {
        self.writer.detach();
    }

    /// Eject the currently active card at timestamp `at` and immediately stop
    /// tracking the slot until another card is inserted. Call [`Self::confirm`]
    /// before this when unconfirmed writes on the departing card should be
    /// captured first. For a deferred eject where `at` is after `system.cut()`,
    /// submit [`Input::CardInserted`] directly and call
    /// [`Self::clear_active_card`] after confirming the cut at `at`.
    ///
    /// # Errors
    /// Returns [`SubmitError`] if `at` is rejected by the machine input queue.
    pub fn eject_card(
        &mut self,
        system: &mut System<NeoGeo>,
        at: Time,
    ) -> Result<Option<CardId>, SubmitError> {
        system.submit_neogeo(at, Input::CardInserted(false))?;
        Ok(self.active_card.take())
    }

    /// Clear the active card pointer after a deferred timestamped eject event
    /// has reached its confirmed cut (see [`Self::eject_card`]).
    pub fn clear_active_card(&mut self) -> Option<CardId> {
        self.active_card.take()
    }

    /// Look up the card `card_id` for the slot, without a change of the machine
    /// or of the store.
    ///
    /// If this session already holds a newer confirmed/in-flight/durable copy
    /// of `card_id` (e.g. after ejecting and reinserting the same card), that
    /// in-session image wins over `loaded_sealed`. A card that nobody has is
    /// blank and takes `default_write_protected`.
    ///
    /// # Errors
    /// As [`Self::insert_card`].
    pub fn stage_card(
        &self,
        card_id: CardId,
        loaded_sealed: Option<&[u8]>,
        expected_head: u64,
        default_write_protected: bool,
    ) -> Result<StagedCard, OpenError> {
        let decoded = loaded_sealed
            .map(|bytes| decode_card(bytes, card_id, expected_head))
            .transpose()?;
        let in_session = self.writer.newest_card(&card_id);
        let card = in_session.or(decoded.as_ref()).cloned();
        let card = card.unwrap_or_else(|| {
            let mut blank = CardBody::new_blank(card_id);
            blank.write_protected = default_write_protected;
            blank
        });
        Ok(StagedCard {
            card,
            decoded,
            expected_head,
        })
    }

    /// Follow `staged` from now on. Call this once the card is in the slot.
    pub fn track_card(&mut self, staged: StagedCard) {
        let id = staged.card.id;
        self.writer
            .track_card(id, staged.expected_head, staged.decoded);
        self.active_card = Some(id);
    }

    fn mount_card(&mut self, system: &mut System<NeoGeo>, staged: StagedCard) {
        let card = &staged.card;
        system.neogeo_replace_card(&card.bytes, card.write_protected);
        self.track_card(staged);
    }

    /// Mount (insert or replace) a memory card user object into the slot.
    ///
    /// If this session already holds a newer confirmed/in-flight/durable copy
    /// of `card_id` (e.g. after ejecting and reinserting the same card), that
    /// in-session image wins over `loaded_sealed`.
    ///
    /// # Errors
    /// Returns [`OpenError`] if `loaded_sealed` is corrupt, belongs to a
    /// different card id, or claims a newer generation than `expected_head`.
    pub fn insert_card(
        &mut self,
        system: &mut System<NeoGeo>,
        card_id: CardId,
        loaded_sealed: Option<&[u8]>,
        expected_head: u64,
        default_write_protected: bool,
    ) -> Result<(), OpenError> {
        let staged = self.stage_card(
            card_id,
            loaded_sealed,
            expected_head,
            default_write_protected,
        )?;
        self.mount_card(system, staged);
        Ok(())
    }

    /// Validate `loaded_sealed`, submit [`Input::CardInserted`] at `at`, and
    /// then mount `card_id`.
    ///
    /// # Errors
    /// Returns [`SubmitError`] if `at` is rejected, or an inner [`OpenError`]
    /// if the card member fails validation (in which case nothing is mutated).
    pub fn insert_card_at(
        &mut self,
        system: &mut System<NeoGeo>,
        at: Time,
        card_id: CardId,
        loaded_sealed: Option<&[u8]>,
        expected_head: u64,
        default_write_protected: bool,
    ) -> Result<Result<(), OpenError>, SubmitError> {
        let staged = match self.stage_card(
            card_id,
            loaded_sealed,
            expected_head,
            default_write_protected,
        ) {
            Ok(staged) => staged,
            Err(err) => return Ok(Err(err)),
        };
        system.submit_neogeo(at, Input::CardInserted(true))?;
        self.mount_card(system, staged);
        Ok(Ok(()))
    }

    /// Change the active card's physical write-protect switch at timestamp `at`.
    ///
    /// # Errors
    /// Returns [`SubmitError`] if `at` is rejected by the machine input queue.
    pub fn set_card_write_protect(
        &mut self,
        system: &mut System<NeoGeo>,
        at: Time,
        write_protected: bool,
    ) -> Result<(), SubmitError> {
        system.submit_neogeo(at, Input::CardWriteProtect(write_protected))
    }

    /// Export the live 2,048-byte memory-card image from `system`.
    ///
    /// # Panics
    /// Panics if `system.neogeo_card_bytes().len() != MEMCARD_BYTES`
    /// (unreachable for a validly constructed machine).
    #[must_use]
    pub fn export_card(system: &System<NeoGeo>) -> [u8; MEMCARD_BYTES] {
        let mut out = [0u8; MEMCARD_BYTES];
        out.copy_from_slice(system.neogeo_card_bytes());
        out
    }

    /// Decode a sealed `NPMD` card member for export or inspection.
    ///
    /// # Errors
    /// Returns [`OpenError::CardFormat`] if the member is corrupt or invalid.
    pub fn export_stored_card(sealed: &[u8]) -> Result<CardBody, OpenError> {
        CardBody::open(sealed)
            .map(|(body, _)| body)
            .map_err(OpenError::CardFormat)
    }
}

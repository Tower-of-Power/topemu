// SPDX-License-Identifier: MPL-2.0
//! Session-boundary persistence API for Neo Geo AES and MVS (ADR-0021 "Durable
//! storage", plan D9).
//!
//! Bridges [`crate::neogeo_persist`] with `top_core::System<NeoGeo>`:
//!
//! - Resolves a store load into [`CabinetBoot`], [`CardBoot`] and a sealed
//!   [`RtcSeed`] without reading any wall clock inside `top-core`.
//! - Surfaces [`BiosChangeNotice`] when an MVS cabinet was last run with a
//!   different BIOS and applies the declared [`BiosChangePolicy`].
//! - Manages multiple memory cards as user objects (insert, eject, swap,
//!   write-protect, export).
//! - Feeds [`Writer`] from confirmed cuts only, never from live cursors or
//!   speculative run-ahead frames.
use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use top_core::neogeo::prelude::*;
use top_core::{
    SubmitError, System, Time,
    neogeo::{
        Board, CART_RAM_8K_BYTES, CabinetBoot, CardBoot, CartRamBoot, Fit, Input, NeoGeo,
        board::MEMCARD_BYTES,
        rtc::{Calendar, RtcPolicy, Upd4990a},
    },
};

use crate::neogeo_persist::{
    BiosChangeNotice, BiosChangePolicy, CabinetBody, CabinetId, Capture, CardBody, CardId,
    CartRamBody, CartRamKey, Confirm, DurableBaseline, Expected, FormatError, Job, Lineage, Loaded,
    Notice, Outcome, Warning, Writer,
};

/// How the MVS uPD4990A calendar resolves at a cold open (ADR-0021 "Durable
/// storage" rule 2). Ignored on AES, which has no calendar chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RtcChoice {
    /// Sample the host once. A virgin or fresh cabinet seeds `calendar` with
    /// phase zero; a retained cabinet ignores `calendar` and advances its
    /// stored battery calendar by `now.saturating_sub(anchor)` whole seconds.
    Host { now: u64, calendar: Calendar },
    /// Apply this calendar at every cold boot with zero off-time advance.
    Fixed(Calendar),
    /// Deterministic replay from a previously sealed seed (never touches host time).
    Sealed(RtcSeed),
}

/// Sealed RTC seed recorded in movie/replay headers (ADR-0021 D8/D9).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RtcSeed {
    pub policy: RtcPolicy,
    pub start_calendar: Calendar,
    pub phase_ticks: u32,
    pub applied_off_seconds: u64,
    pub rtc: Upd4990a,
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
    /// Supplied or stored calendar/RTC state is invalid at tick zero.
    RtcInvalid,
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
    /// `Some` on MVS, `None` on AES. Record this in movie/replay headers.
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
    pub rtc: RtcChoice,
    pub bios_policy: BiosChangePolicy,
    pub fit: Fit,
    pub dips: u8,
}

fn valid_calendar(calendar: Calendar) -> bool {
    Calendar::from_record(calendar.to_record()) == calendar
}

fn resolve_rtc(choice: RtcChoice, retained: Option<&CabinetBody>) -> Result<RtcSeed, OpenError> {
    match choice {
        RtcChoice::Sealed(seed) => {
            if !seed.rtc.valid_at(0) || seed.rtc.synced() != 0 {
                return Err(OpenError::RtcInvalid);
            }
            Ok(seed)
        }
        RtcChoice::Fixed(calendar) => {
            if !valid_calendar(calendar) {
                return Err(OpenError::RtcInvalid);
            }
            let rtc = Upd4990a::start(calendar, 0);
            Ok(RtcSeed {
                policy: RtcPolicy::Fixed,
                start_calendar: calendar,
                phase_ticks: 0,
                applied_off_seconds: 0,
                rtc,
            })
        }
        RtcChoice::Host { now, calendar } => {
            if let Some(stored) = retained {
                let elapsed = now.saturating_sub(stored.anchor);
                let mut rtc =
                    Upd4990a::from_battery_bytes(&stored.rtc).ok_or(OpenError::RtcInvalid)?;
                rtc.advance_off_seconds(elapsed);
                let start_calendar = rtc.calendar();
                let phase_ticks = rtc.phase_ticks();
                Ok(RtcSeed {
                    policy: RtcPolicy::Retained,
                    start_calendar,
                    phase_ticks,
                    applied_off_seconds: elapsed,
                    rtc,
                })
            } else {
                if !valid_calendar(calendar) {
                    return Err(OpenError::RtcInvalid);
                }
                let rtc = Upd4990a::start(calendar, 0);
                Ok(RtcSeed {
                    policy: RtcPolicy::Virgin,
                    start_calendar: calendar,
                    phase_ticks: 0,
                    applied_off_seconds: 0,
                    rtc,
                })
            }
        }
    }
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

    let (active_cabinet_id, cabinet_boot, rtc_seed) = match req.board {
        Board::Aes => {
            if req.cabinet_id.is_some() || req.loaded.cabinet.is_some() {
                return Err(OpenError::CabinetOnAes);
            }
            (None, CabinetBoot::default(), None)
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
                            // With `RtcChoice::Host`, `retained` is `None`, so RTC
                            // resolves as `RtcPolicy::Virgin` (no retained anchor).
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
            let seed = resolve_rtc(req.rtc, retained.as_ref())?;
            let backup = retained.map(|cab| cab.backup);
            let boot = CabinetBoot {
                fit: req.fit,
                dips: req.dips,
                rtc_policy: seed.policy,
                rtc: seed.rtc,
                backup,
            };
            (Some(active_id), boot, Some(seed))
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
            writer: Writer::new(expected, baseline),
        },
        warnings: req.loaded.warnings.clone(),
    })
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
    writer: Writer,
}

impl NeoGeoSaves {
    /// Access the underlying generation-checked writer (e.g. to call `pump`).
    pub fn writer(&mut self) -> &mut Writer {
        &mut self.writer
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

    /// Capture dirty cabinet and active card bytes at a confirmed cut.
    ///
    /// Never call this on a live cursor or during speculative run-ahead.
    pub fn confirm(&mut self, system: &System<NeoGeo>, anchor: u64) -> Confirm {
        self.confirm_with_cart_rams(system, anchor, &[])
    }

    /// As [`Self::confirm`], also capturing the fitted slot-0 cartridge battery
    /// RAM under `key` when the machine carries one (S-NG-PROT R6, plan D9).
    pub fn confirm_cart_ram(
        &mut self,
        system: &System<NeoGeo>,
        anchor: u64,
        key: CartRamKey,
    ) -> Confirm {
        if let Some(bytes) = system.neogeo_cart_ram() {
            let body = CartRamBody {
                key,
                bytes: bytes.to_vec(),
            };
            self.confirm_with_cart_rams(system, anchor, &[body])
        } else {
            self.confirm(system, anchor)
        }
    }

    /// As [`Self::confirm`], also capturing any battery-backed cartridge RAM
    /// images fitted to the cabinet (S-NG-PROT R6).
    pub fn confirm_with_cart_rams(
        &mut self,
        system: &System<NeoGeo>,
        anchor: u64,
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
        let cabinet = if let (Some(id), Some(backup), Some(rtc)) =
            (self.cabinet_id, system.neogeo_backup(), system.neogeo_rtc())
        {
            Some(CabinetBody {
                id,
                bios_sha256: self.bios_sha256,
                anchor,
                rtc: rtc.to_battery_bytes(cut),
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
        self.writer.confirm(
            cut,
            Capture {
                cabinet,
                card,
                cart_rams: cart_rams.to_vec(),
            },
        )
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

    fn mount_card(
        &mut self,
        system: &mut System<NeoGeo>,
        card_id: CardId,
        decoded: Option<CardBody>,
        expected_head: u64,
        default_write_protected: bool,
    ) {
        let effective = if let Some(in_session) = self.writer.newest_card(&card_id) {
            in_session.clone()
        } else if let Some(ref card) = decoded {
            card.clone()
        } else {
            let mut blank = CardBody::new_blank(card_id);
            blank.write_protected = default_write_protected;
            blank
        };
        self.writer.track_card(card_id, expected_head, decoded);
        system.neogeo_replace_card(&effective.bytes, effective.write_protected);
        self.active_card = Some(card_id);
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
        let decoded = loaded_sealed
            .map(|bytes| decode_card(bytes, card_id, expected_head))
            .transpose()?;
        self.mount_card(
            system,
            card_id,
            decoded,
            expected_head,
            default_write_protected,
        );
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
        let decoded = match loaded_sealed
            .map(|bytes| decode_card(bytes, card_id, expected_head))
            .transpose()
        {
            Ok(decoded) => decoded,
            Err(err) => return Ok(Err(err)),
        };
        system.submit_neogeo(at, Input::CardInserted(true))?;
        self.mount_card(
            system,
            card_id,
            decoded,
            expected_head,
            default_write_protected,
        );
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

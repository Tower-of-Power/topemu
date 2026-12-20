// SPDX-License-Identifier: MPL-2.0
//! Host-side delivery for the common ComLynx cut (ADR-0027 §7).

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::{cmp::Ordering, num::NonZeroU64};
use top_core::{
    Inspect, Observer, Rewind, RuleMatch, RunOutcome, Slot, SubmitError, System, av,
    cartridge::lynx::{BootMode, CatalogueStatus, Model, Resolved, Rotation, SaveWarning},
    lynx::{
        LYNX_HEIGHT, LYNX_WIDTH, Lynx, LynxBoot, LynxClaim, LynxConfig, LynxInput, LynxModel,
        check_lynx_claim,
        link::{LynxLink, LynxLinkMachine, LynxLinkOutput, LynxLinkPicture, LynxSeat},
    },
};
use top_host_api::{AudioSink, DebugError, EventError, PcmBatch, Ratio, StateError, Time};
use top_state::{HashCache, Scratch, StateHash, xxh64};

use crate::{
    IntegrityClaim, IntegrityGate, LynxInitialSaves, LynxLaunchError, LynxPresentation,
    LynxSaveStore, SaveWrite, WriteAck, lynx::LYNX_FRAME_CUT, persistence::SaveRam,
    state::positional_error,
};

mod netplay;
pub use netplay::{
    LynxNetplayError, LynxNetplayInput, LynxNetplayOutcome, LynxNetplaySession, LynxPeerIdentity,
};

const HZ: u32 = 48_000;
const RATE: Ratio = Ratio {
    numerator: HZ as u64,
    denominator: NonZeroU64::MIN,
};
const MAGIC: &[u8; 8] = b"TOPLXLKM";
const MOVIE_VERSION: u8 = 1;
const ENTRY_LEN: usize = 19;
const SEATS: usize = LynxSeat::ALL.len();

/// Cold launch parameters for one seat. The full file hash uses the same
/// SHA-256 key as standalone Lynx saves, including any cartridge header.
pub struct LynxLinkSeatBoot<'a, 'rom> {
    pub cart: &'a Resolved<'rom>,
    pub image_sha256: [u8; 32],
    pub config: LynxConfig,
    pub boot: Option<LynxBoot>,
    pub initial: LynxInitialSaves<'a>,
}

#[derive(Debug)]
pub enum LynxLinkLaunchError {
    Topology,
    Seat {
        seat: LynxSeat,
        error: LynxLaunchError,
    },
    State(top_state::StateError),
}

/// Resolve a durable slot before opening the session. Use this same filename
/// for the initial read and every acknowledged write.
#[must_use]
pub fn lynx_link_save_filename(
    image_sha256: [u8; 32],
    seat: LynxSeat,
    store: LynxSaveStore,
) -> String {
    use core::fmt::Write as _;
    let mut name = String::from("lynx-");
    for byte in image_sha256 {
        let _ = write!(name, "{byte:02x}");
    }
    if seat != LynxSeat::A {
        let _ = write!(name, "-link-{}", seat.index() + 1);
    }
    name.push_str(match store {
        LynxSaveStore::Eeprom => ".e2p",
        LynxSaveStore::Nvram => ".nvram",
    });
    name
}

const fn store_index(store: LynxSaveStore) -> usize {
    match store {
        LynxSaveStore::Eeprom => 0,
        LynxSaveStore::Nvram => 1,
    }
}

struct Seat {
    image_sha256: [u8; 32],
    saves: [SaveRam; 2],
    staged: Option<u64>,
    save_warnings: [Option<SaveWarning>; 2],
    response: Vec<[u16; 3]>,
    stock: bool,
    presentation: LynxPresentation,
    patches: top_cheats::Patches,
    informed: bool,
}

impl Seat {
    fn confirm_flushed(&mut self, system: &mut System<LynxLink>, seat: LynxSeat) {
        if let Some(generation) = self.staged
            && self.saves.iter_mut().all(|save| save.offer().is_none())
            && system.lynx_link_confirm_saved(seat, generation)
        {
            self.staged = None;
        }
    }

    fn stage(&mut self, system: &mut System<LynxLink>, seat: LynxSeat) {
        if system.lynx_link_dirty_generation(seat) != self.staged
            && let Some(snapshot) = system.lynx_link_durable_snapshot(seat)
        {
            for (save, image) in self.saves.iter_mut().zip([snapshot.eeprom, snapshot.nvram]) {
                if let Some(image) = image {
                    save.confirm(&image);
                }
            }
            self.staged = Some(snapshot.generation);
        }
        self.confirm_flushed(system, seat);
    }
}

#[derive(Default)]
struct Pcm {
    first: u64,
    frames: Vec<[i16; 2]>,
}

struct Capture<'a> {
    pcm: &'a mut [Pcm],
    seats: Option<&'a mut [Seat]>,
}

impl LynxLinkOutput for Capture<'_> {
    fn picture(&mut self, seat: LynxSeat, picture: LynxLinkPicture<'_>) {
        let Some(seats) = &mut self.seats else { return };
        let host = &mut seats[seat.index()];
        if !host.presentation.ghosting {
            return;
        }
        let samples = picture.pixels.chunks_exact(2).map(panel_rgb);
        if host.response.is_empty() {
            host.response
                .extend(samples.map(|rgb| rgb.map(|channel| channel << 8)));
        } else {
            for (history, rgb) in host.response.iter_mut().zip(samples) {
                for (held, fresh) in history.iter_mut().zip(rgb) {
                    let fresh = u32::from(fresh) << 8;
                    *held = u16::try_from((3 * fresh + u32::from(*held) + 2) / 4)
                        .expect("Q8.8 colour response");
                }
            }
        }
    }

    fn pcm(&mut self, seat: LynxSeat, batch: av::PcmBatch<'_>) {
        debug_assert_eq!(batch.rate, HZ);
        let pcm = &mut self.pcm[seat.index()];
        if pcm.frames.is_empty() {
            pcm.first = batch.first;
        }
        debug_assert_eq!(pcm.first + pcm.frames.len() as u64, batch.first);
        pcm.frames.extend_from_slice(batch.frames);
    }
}

/// Canonical packed raster and ADR-0005 PCM digests. A missing raster means
/// that seat has yet to complete a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LynxLinkDigests {
    pub raster: Option<u64>,
    pub aud1: Option<u64>,
}

/// Seat-qualified effects and presentation for an ordered ComLynx link.
pub struct LynxLinkSession {
    system: System<LynxLink>,
    recovery: Box<Slot<LynxLinkMachine>>,
    scratch: Box<Scratch<LynxLinkMachine>>,
    hash: HashCache,
    seats: Vec<Seat>,
    focus: LynxSeat,
    pcm: Vec<Pcm>,
    digests: Vec<LynxLinkDigests>,
    gate: IntegrityGate,
    detached: bool,
    movie: Option<LynxLinkMovie>,
    playback: Option<Playback>,
}

impl LynxLinkSession {
    /// Start a complete linked session after preflighting all seats.
    ///
    /// # Errors
    /// Refuses invalid topology, invalid media or saves, and unqualified claims.
    pub fn boot<'a, 'rom>(
        seats: impl IntoIterator<Item = LynxLinkSeatBoot<'a, 'rom>>,
        anchor: LynxSeat,
        claim: Option<IntegrityClaim>,
        instance: NonZeroU64,
    ) -> Result<Self, LynxLinkLaunchError> {
        let boots: Vec<_> = seats.into_iter().take(SEATS + 1).collect();
        let count = boots.len();
        if !(2..=SEATS).contains(&count) || anchor.index() >= count {
            return Err(LynxLinkLaunchError::Topology);
        }
        if let Some(claim) = claim {
            for (&seat, boot) in LynxSeat::ALL.iter().zip(&boots) {
                check_lynx_claim(
                    core_claim(claim),
                    matches!(boot.cart.boot_mode(), BootMode::BllDirectLoad { .. }),
                )
                .map_err(|error| seat_error(seat, LynxLaunchError::Machine(error)))?;
            }
        }
        let mut machines = Vec::with_capacity(count);
        let mut seats = Vec::with_capacity(count);
        for (seat, boot) in LynxSeat::ALL.into_iter().zip(boots) {
            let (machine, host) =
                boot_seat(boot, instance).map_err(|error| seat_error(seat, error))?;
            if claim.is_some() && !host.stock {
                return Err(seat_error(
                    seat,
                    LynxLaunchError::Integrity(DebugError::Refused),
                ));
            }
            machines.push(machine);
            seats.push(host);
        }
        let system = System::lynx_link_from_seats_with_anchor(machines, anchor, instance)
            .map_err(LynxLinkLaunchError::State)?;
        let (scratch, hash) = system.hash_tools();
        let mut gate = IntegrityGate::default();
        if let Some(claim) = claim {
            gate.enter(claim);
        }
        Ok(Self {
            recovery: Box::new(system.slot()),
            system,
            scratch: Box::new(scratch),
            hash,
            seats,
            focus: LynxSeat::A,
            pcm: (0..count).map(|_| Pcm::default()).collect(),
            digests: vec![LynxLinkDigests::default(); count],
            gate,
            detached: false,
            movie: None,
            playback: None,
        })
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub fn seat_count(&self) -> usize {
        self.seats.len()
    }

    #[must_use]
    pub const fn anchor(&self) -> LynxSeat {
        self.system.lynx_link_anchor()
    }

    /// # Errors
    /// Requires a qualified cold boot on every seat.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        self.gate.check_entry(self.cut().edge)?;
        if self.movie.is_some()
            || self.playback.is_some()
            || self
                .seats
                .iter()
                .any(|seat| !seat.stock || seat.informed || !seat.patches.is_empty())
        {
            return Err(DebugError::Refused);
        }
        self.gate.enter(claim);
        Ok(())
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.gate.active_claim()
    }

    pub fn leave_integrity_claim(&mut self) {
        if self.active_integrity_claim() == Some(IntegrityClaim::Verify) {
            self.playback = None;
        }
        self.gate.leave();
    }

    /// # Errors
    /// Refuses an absent seat.
    pub fn set_audio_focus(&mut self, seat: LynxSeat) -> Result<(), EventError> {
        if seat.index() >= self.seats.len() {
            return Err(EventError::Unsupported);
        }
        self.focus = seat;
        Ok(())
    }

    /// # Errors
    /// Refuses an absent seat. Final presentation is admitted under every claim.
    pub fn set_presentation(
        &mut self,
        seat: LynxSeat,
        presentation: LynxPresentation,
    ) -> Result<(), EventError> {
        let host = self
            .seats
            .get_mut(seat.index())
            .ok_or(EventError::Unsupported)?;
        if host.presentation.ghosting != presentation.ghosting {
            host.response.clear();
        }
        host.presentation = presentation;
        Ok(())
    }

    #[must_use]
    pub fn presentation(&self, seat: LynxSeat) -> Option<LynxPresentation> {
        Some(self.seats.get(seat.index())?.presentation)
    }

    #[must_use]
    pub fn picture(&self, seat: LynxSeat) -> Option<LynxLinkPicture<'_>> {
        self.system.lynx_link_picture(seat)
    }

    /// Dimensions of the seat's rotated final presentation.
    #[must_use]
    pub fn presented_size(&self, seat: LynxSeat) -> Option<(usize, usize)> {
        Some(match self.presentation(seat)?.rotation {
            Rotation::None => (LYNX_WIDTH, LYNX_HEIGHT),
            Rotation::Cw90 | Rotation::Ccw90 => (LYNX_HEIGHT, LYNX_WIDTH),
        })
    }

    /// Read a final display pixel after rotation, LCD response and backlight.
    #[must_use]
    pub fn presented_rgb(&self, seat: LynxSeat, x: usize, y: usize) -> Option<[u8; 3]> {
        let picture = self.picture(seat)?;
        let host = self.seats.get(seat.index())?;
        let (width, height) = self.presented_size(seat)?;
        if x >= width || y >= height {
            return None;
        }
        let (flipped, _, lynx_ii) = self.system.lynx_link_display_flags(seat)?;
        if lynx_ii && !host.presentation.backlight {
            return Some([0; 3]);
        }
        let (x, y) = match host.presentation.rotation {
            Rotation::None => (x, y),
            Rotation::Cw90 => (y, LYNX_HEIGHT - 1 - x),
            Rotation::Ccw90 => (LYNX_WIDTH - 1 - y, x),
        };
        let (x, y) = if host.presentation.follow_flip && flipped {
            (LYNX_WIDTH - 1 - x, LYNX_HEIGHT - 1 - y)
        } else {
            (x, y)
        };
        let i = y * LYNX_WIDTH + x;
        let rgb = host.response.get(i).map_or_else(
            || panel_rgb(&picture.pixels[2 * i..2 * i + 2]),
            |channels| channels.map(|channel| channel >> 8),
        );
        Some(rgb.map(|channel| channel.to_le_bytes()[0]))
    }

    #[must_use]
    pub fn digests(&self, seat: LynxSeat) -> Option<LynxLinkDigests> {
        self.digests.get(seat.index()).copied()
    }

    /// Map libretro pad bits through this seat's presentation.
    ///
    /// # Errors
    /// Refuses missing seats, playback overrides and invalid or full input queues.
    pub fn submit_pad(&mut self, seat: LynxSeat, at: Time, buttons: u16) -> Result<(), EventError> {
        let presentation = self.presentation(seat).ok_or(EventError::Unsupported)?;
        let (flipped, left_hand, _) = self
            .system
            .lynx_link_display_flags(seat)
            .ok_or(EventError::Unsupported)?;
        let (buttons, pause) = map_pad(presentation, buttons, flipped, left_hand);
        self.submit_contacts(seat, at, buttons, pause)
    }

    /// Submit physical pad contacts before Suzy's LEFTHAND wiring.
    ///
    /// # Errors
    /// Refuses playback overrides, missing seats and invalid or full input queues.
    pub fn submit_contacts(
        &mut self,
        seat: LynxSeat,
        at: Time,
        buttons: u8,
        pause: bool,
    ) -> Result<(), EventError> {
        if self.playback.is_some() || self.active_integrity_claim() == Some(IntegrityClaim::Verify)
        {
            return Err(EventError::Refused);
        }
        let entry = MovieEntry {
            seat,
            accepted: self.cut(),
            at,
            buttons,
            pause,
        };
        admit(&mut self.system, entry)?;
        if let Some(movie) = &mut self.movie {
            movie.entries.push(entry);
        }
        Ok(())
    }

    /// Run to the anchor's selected exclusive cut and deliver the focused PCM.
    ///
    /// # Errors
    /// Refuses failed replay admissions and invalid machine cuts.
    pub fn run_frame(&mut self, sink: &mut impl AudioSink) -> Result<Time, EventError> {
        self.feed_playback()?;
        let end = self.advance(true).map_err(|_| EventError::Refused)?;
        self.update_digests();
        if !self.detached && self.active_integrity_claim() != Some(IntegrityClaim::Verify) {
            for (seat, host) in LynxSeat::ALL.into_iter().zip(&mut self.seats) {
                host.stage(&mut self.system, seat);
            }
        }
        self.deliver_pcm(sink);
        Ok(end)
    }

    fn update_digests(&mut self) {
        for (seat, digest) in LynxSeat::ALL.into_iter().zip(&mut self.digests) {
            let pcm = &self.pcm[seat.index()];
            *digest = LynxLinkDigests {
                raster: self
                    .system
                    .lynx_link_picture(seat)
                    .map(|picture| xxh64(0, picture.pixels)),
                aud1: (!pcm.frames.is_empty())
                    .then(|| av::audio_digest(pcm.first, &pcm.frames))
                    .flatten(),
            };
        }
    }

    fn deliver_pcm(&self, sink: &mut impl AudioSink) {
        let pcm = &self.pcm[self.focus.index()];
        if !pcm.frames.is_empty() {
            sink.push(PcmBatch {
                first: pcm.first,
                rate: RATE,
                frames: &pcm.frames,
            });
        }
    }

    fn advance(&mut self, retained: bool) -> Result<Time, StateError> {
        for (seat, host) in LynxSeat::ALL.into_iter().zip(&self.seats) {
            if !host.patches.ram_is_empty() {
                top_cheats::apply_ram(
                    top_cheats::System::Lynx,
                    &host.patches,
                    &mut Dram(&mut self.system, seat),
                );
            }
        }
        let end = self.system.next_frame_cut();
        for pcm in &mut self.pcm {
            pcm.frames.clear();
        }
        match self.system.run_lynx_link_with_output(
            end,
            &mut self.recovery,
            &mut Capture {
                pcm: &mut self.pcm,
                seats: retained.then_some(self.seats.as_mut_slice()),
            },
        ) {
            RunOutcome::Reached(cut) => Ok(cut),
            _ => Err(StateError::Invalid),
        }
    }

    /// Simulate one field and restore the exact entry slot before returning.
    ///
    /// # Errors
    /// Refuses claims, recordings, playback, or invalid cuts.
    pub fn speculate_frame(&mut self) -> Result<Time, StateError> {
        self.check_edit().map_err(|_| StateError::Refused)?;
        self.system
            .save(&mut self.recovery)
            .map_err(positional_error)?;
        let result = self.advance(false);
        self.system
            .load(&mut self.recovery)
            .map_err(positional_error)?;
        result
    }

    #[must_use]
    pub fn save_warnings(&self, seat: LynxSeat) -> Option<[Option<SaveWarning>; 2]> {
        self.seats.get(seat.index()).map(|host| host.save_warnings)
    }

    #[must_use]
    pub fn save_filename(&self, seat: LynxSeat, store: LynxSaveStore) -> Option<String> {
        let host = self.seats.get(seat.index())?;
        (!host.saves[store_index(store)].persisted.is_empty())
            .then(|| lynx_link_save_filename(host.image_sha256, seat, store))
    }

    #[must_use]
    pub fn persisted_save(&self, seat: LynxSeat, store: LynxSaveStore) -> Option<&[u8]> {
        self.seats
            .get(seat.index())
            .map(|host| host.saves[store_index(store)].persisted.as_slice())
    }

    pub fn save_write(&mut self, seat: LynxSeat, store: LynxSaveStore) -> Option<&SaveWrite> {
        self.seats.get_mut(seat.index())?.saves[store_index(store)].offer()
    }

    pub fn acknowledge_save(
        &mut self,
        seat: LynxSeat,
        store: LynxSaveStore,
        id: u64,
        ack: WriteAck,
    ) -> bool {
        let Some(host) = self.seats.get_mut(seat.index()) else {
            return false;
        };
        let accepted = host.saves[store_index(store)].acknowledge(id, ack);
        if accepted && ack == WriteAck::Complete && !self.detached {
            host.confirm_flushed(&mut self.system, seat);
        }
        accepted
    }

    /// # Errors
    /// Refuses a provisional cut.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        self.system
            .state_hash(&mut self.scratch, &mut self.hash)
            .map_err(positional_error)
    }

    /// Capture an identity-bound Positional checkpoint.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    pub fn save_state(&mut self) -> Result<Vec<u8>, StateError> {
        let mut bytes = vec![0; self.system.lynx_link_positional_len()];
        self.system
            .lynx_link_encode(&mut bytes, &mut self.scratch)
            .map_err(positional_error)?;
        Ok(bytes)
    }

    /// # Errors
    /// Refuses claims and incompatible or corrupt checkpoints.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.check_edit().map_err(|_| StateError::Refused)?;
        self.restore(bytes)
    }

    /// Restore a prior checkpoint while retaining any confirmed write offers.
    ///
    /// # Errors
    /// Refuses claims and incompatible or corrupt checkpoints.
    pub fn rewind(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.load_state(bytes)
    }

    fn restore(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.system
            .lynx_link_decode(bytes, &mut self.scratch)
            .map_err(positional_error)?;
        self.detached = true;
        for host in &mut self.seats {
            host.response.clear();
        }
        self.digests.fill(LynxLinkDigests::default());
        self.gate.invalidate_cold_boot();
        Ok(())
    }

    /// # Errors
    /// Refuses claims, movies, and absent seats.
    pub fn set_informed_overlays(
        &mut self,
        seat: LynxSeat,
        enabled: bool,
    ) -> Result<(), DebugError> {
        if enabled {
            self.check_edit()?;
        }
        self.seats
            .get_mut(seat.index())
            .ok_or(DebugError::InvalidTarget)?
            .informed = enabled;
        if enabled {
            self.gate.invalidate_cold_boot();
        }
        Ok(())
    }

    /// # Errors
    /// Refuses claims, movies, and invalid seat addresses.
    pub fn debug_write_dram(
        &mut self,
        seat: LynxSeat,
        address: u16,
        value: u8,
    ) -> Result<(), DebugError> {
        self.check_edit()?;
        if !self.system.lynx_link_write_dram(seat, address, value) {
            return Err(DebugError::InvalidTarget);
        }
        self.gate.record_outside_write();
        Ok(())
    }

    /// Attach an armed observer for one common interval.
    ///
    /// # Errors
    /// Refuses claims and active movies before attaching the observer.
    pub fn run_debug_until<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
    ) -> Result<RunOutcome<R>, DebugError>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.check_edit()?;
        self.gate.invalidate_cold_boot();
        for host in &mut self.seats {
            host.response.clear();
        }
        self.digests.fill(LynxLinkDigests::default());
        let mut endpoint = self.system.slot();
        Ok(self
            .system
            .run_lynx_link_stoppable(inspect, target, &mut self.recovery, &mut endpoint))
    }

    /// # Errors
    /// Refuses claims, movies, absent seats and patches outside that seat's board.
    pub fn set_patches(
        &mut self,
        seat: LynxSeat,
        patches: top_cheats::Patches,
    ) -> Result<(), DebugError> {
        self.check_edit()?;
        let host = self
            .seats
            .get_mut(seat.index())
            .ok_or(DebugError::InvalidTarget)?;
        patches
            .validate_for(top_cheats::System::Lynx)
            .map_err(|_| DebugError::InvalidTarget)?;
        if !patches.rom_is_empty() || !host.patches.rom_is_empty() {
            let writes: Vec<_> = patches.lynx_rom_writes().collect();
            if !self.system.lynx_link_patch_rom(seat, &writes) {
                return Err(DebugError::InvalidTarget);
            }
        }
        if !patches.is_empty() {
            self.gate.record_outside_write();
        }
        host.patches = patches;
        Ok(())
    }

    fn check_edit(&self) -> Result<(), DebugError> {
        if self.movie.is_some() || self.playback.is_some() {
            return Err(DebugError::Refused);
        }
        self.gate.check().map_err(|_| DebugError::Refused)
    }
}

fn seat_error(seat: LynxSeat, error: LynxLaunchError) -> LynxLinkLaunchError {
    LynxLinkLaunchError::Seat { seat, error }
}

fn boot_seat(
    boot: LynxLinkSeatBoot<'_, '_>,
    instance: NonZeroU64,
) -> Result<(System<Lynx>, Seat), LynxLaunchError> {
    let mut machine =
        System::lynx_power_on_resolved_optional_boot(boot.config, boot.boot, boot.cart, instance)
            .map_err(LynxLaunchError::Machine)?;
    let verified = matches!(boot.cart.catalogue_status(), CatalogueStatus::Known(entry)
        if entry.geometry == boot.cart.board().geometry && entry.eeprom == Some(boot.cart.board().eeprom));
    let model = match boot.config.model {
        LynxModel::LynxI => Model::LynxI,
        LynxModel::LynxII => Model::LynxII,
    };
    let stock = verified
        && !machine.lynx_bll_active()
        && machine.lynx_stock_boot()
        && boot
            .cart
            .required_model()
            .is_none_or(|required| required == model)
        && boot.config.seed == LynxConfig::default().seed;
    let eeprom = boot
        .initial
        .eeprom
        .map(|bytes| machine.lynx_import_eeprom(Some(bytes)))
        .transpose()
        .map_err(LynxLaunchError::Save)?
        .flatten();
    let nvram = boot
        .initial
        .nvram
        .map(|bytes| machine.lynx_import_nvram(Some(bytes)))
        .transpose()
        .map_err(LynxLaunchError::Save)?
        .flatten();
    let host = Seat {
        image_sha256: boot.image_sha256,
        saves: [
            SaveRam::new(machine.lynx_eeprom_bytes().unwrap_or_default()),
            SaveRam::new(&machine.lynx_nvram_bytes()),
        ],
        staged: None,
        save_warnings: [eeprom, nvram],
        response: Vec::new(),
        stock,
        presentation: LynxPresentation {
            rotation: boot.cart.rotation(),
            ..LynxPresentation::default()
        },
        patches: top_cheats::Patches::new(),
        informed: false,
    };
    Ok((machine, host))
}

const fn core_claim(claim: IntegrityClaim) -> LynxClaim {
    match claim {
        IntegrityClaim::Hardcore => LynxClaim::Hardcore,
        IntegrityClaim::Ranked => LynxClaim::Ranked,
        IntegrityClaim::Verify => LynxClaim::Verify,
    }
}

struct Dram<'a>(&'a mut System<LynxLink>, LynxSeat);

impl top_cheats::Memory for Dram<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        assert!(self.0.lynx_link_write_dram(
            self.1,
            u16::try_from(address).expect("validated DRAM address"),
            value
        ));
    }
}

fn panel_rgb(sample: &[u8]) -> [u16; 3] {
    let gbr = u16::from_be_bytes([sample[0], sample[1]]);
    [0, 8, 4].map(|shift| ((gbr >> shift) & 15) * 17)
}

fn map_pad(options: LynxPresentation, buttons: u16, flipped: bool, left_hand: bool) -> (u8, bool) {
    let directions = match options.rotation {
        Rotation::None => [0x80, 0x40, 0x20, 0x10],
        Rotation::Cw90 => [0x20, 0x10, 0x40, 0x80],
        Rotation::Ccw90 => [0x10, 0x20, 0x80, 0x40],
    };
    let mut contact = 0;
    for (host, physical) in directions.into_iter().enumerate() {
        if buttons & (1 << (host + 4)) != 0 {
            contact |= physical;
        }
    }
    if options.follow_flip && flipped && !left_hand {
        contact = ((contact & 0xa0) >> 1) | ((contact & 0x50) << 1);
    }
    for (host, physical) in [(8, 1), (0, 2), (10, 8), (11, 4)] {
        if buttons & (1 << host) != 0 {
            contact |= physical;
        }
    }
    (contact, buttons & (1 << 3) != 0)
}

#[derive(Clone, Copy)]
struct MovieEntry {
    seat: LynxSeat,
    accepted: Time,
    at: Time,
    buttons: u8,
    pause: bool,
}

fn admit(system: &mut System<LynxLink>, entry: MovieEntry) -> Result<(), EventError> {
    submit_input(
        system,
        entry.seat,
        entry.at,
        LynxInput::Pad {
            buttons: entry.buttons,
            pause: entry.pause,
        },
    )
}

fn submit_input(
    system: &mut System<LynxLink>,
    seat: LynxSeat,
    at: Time,
    input: LynxInput,
) -> Result<(), EventError> {
    system
        .submit_lynx_link(seat, at, input)
        .map_err(|error| match error {
            SubmitError::Past => EventError::Past,
            SubmitError::Full => EventError::Full,
            SubmitError::Invalid => EventError::Unsupported,
        })
}

struct Playback {
    entries: Vec<MovieEntry>,
    cursor: usize,
}

/// Portable seat-qualified pad log with an identity-bound start checkpoint.
pub struct LynxLinkMovie {
    topology: [u8; 2],
    fingerprint: [u8; 16],
    checkpoint: Vec<u8>,
    entries: Vec<MovieEntry>,
    sealed: bool,
}

impl LynxLinkMovie {
    /// # Errors
    /// Refuses a checkpoint whose size exceeds the archive format.
    pub fn encode(&self) -> Result<Vec<u8>, StateError> {
        let len = u32::try_from(self.checkpoint.len()).map_err(|_| StateError::Invalid)?;
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&[MOVIE_VERSION, LYNX_FRAME_CUT]);
        bytes.extend_from_slice(&self.topology);
        bytes.extend_from_slice(&self.fingerprint);
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&self.checkpoint);
        for entry in &self.entries {
            bytes.extend_from_slice(&entry.accepted.edge.to_le_bytes());
            bytes.extend_from_slice(&entry.at.edge.to_le_bytes());
            bytes.extend_from_slice(&[entry.seat as u8, entry.buttons, u8::from(entry.pause)]);
        }
        bytes.extend_from_slice(&xxh64(0, &bytes).to_le_bytes());
        Ok(bytes)
    }

    /// # Errors
    /// Rejects invalid topology, frame-cut convention, checksum and pad entries.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let (body, checksum) = bytes.split_last_chunk::<8>().ok_or(StateError::Invalid)?;
        let header = body
            .strip_prefix(MAGIC)
            .and_then(|header| header.strip_prefix(&[MOVIE_VERSION, LYNX_FRAME_CUT]))
            .ok_or(StateError::Incompatible)?;
        let (topology, rest) = header.split_first_chunk::<2>().ok_or(StateError::Invalid)?;
        let [count, anchor] = *topology;
        if !(2..=8).contains(&count) || anchor >= count {
            return Err(StateError::Incompatible);
        }
        if xxh64(0, body) != u64::from_le_bytes(*checksum) {
            return Err(StateError::Invalid);
        }
        let (fingerprint, rest) = rest.split_first_chunk::<16>().ok_or(StateError::Invalid)?;
        let (len, rest) = rest.split_first_chunk::<4>().ok_or(StateError::Invalid)?;
        let (checkpoint, entries) = rest
            .split_at_checked(u32::from_le_bytes(*len) as usize)
            .ok_or(StateError::Invalid)?;
        let (entries, spare) = entries.as_chunks::<ENTRY_LEN>();
        if !spare.is_empty() {
            return Err(StateError::Invalid);
        }
        let mut previous = 0;
        let entries = entries
            .iter()
            .map(|bytes| {
                let (accepted, rest) = bytes.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
                let (at, tail) = rest.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
                let accepted = u64::from_le_bytes(*accepted);
                let at = u64::from_le_bytes(*at);
                if accepted < previous
                    || at < accepted
                    || at == u64::MAX
                    || tail[0] >= count
                    || tail[2] > 1
                {
                    return Err(StateError::Invalid);
                }
                previous = accepted;
                Ok(MovieEntry {
                    seat: LynxSeat::ALL[usize::from(tail[0])],
                    accepted: Time::lynx(accepted),
                    at: Time::lynx(at),
                    buttons: tail[1],
                    pause: tail[2] != 0,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            topology: *topology,
            fingerprint: *fingerprint,
            checkpoint: checkpoint.to_vec(),
            entries,
            sealed: true,
        })
    }
}

impl LynxLinkSession {
    fn topology(&self) -> [u8; 2] {
        [
            u8::try_from(self.seats.len()).expect("validated seat count"),
            self.anchor() as u8,
        ]
    }

    /// Start recording physical inputs alongside their admission cuts.
    ///
    /// # Errors
    /// Refuses claims, active cheats or overlays, recording and playback.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        self.check_edit().map_err(|_| StateError::Refused)?;
        if self
            .seats
            .iter()
            .any(|seat| seat.informed || !seat.patches.is_empty())
        {
            return Err(StateError::Refused);
        }
        self.movie = Some(LynxLinkMovie {
            topology: self.topology(),
            fingerprint: self.system.lynx_link_fingerprint(),
            checkpoint: self.save_state()?,
            entries: Vec::new(),
            sealed: false,
        });
        Ok(())
    }

    pub fn finish_movie(&mut self) -> Option<LynxLinkMovie> {
        self.movie.take()
    }

    /// Load an identity-matched recording. Verify accepts a sealed recording only
    /// when its checkpoint matches the machine's existing cold boot.
    ///
    /// # Errors
    /// Refuses incompatible topology, claim, cheats or an invalid checkpoint.
    pub fn start_playback(&mut self, movie: LynxLinkMovie) -> Result<(), StateError> {
        if movie.topology != self.topology()
            || movie.fingerprint != self.system.lynx_link_fingerprint()
        {
            return Err(StateError::Incompatible);
        }
        if self.movie.is_some()
            || self.playback.is_some()
            || self
                .seats
                .iter()
                .any(|seat| seat.informed || !seat.patches.is_empty())
        {
            return Err(StateError::Refused);
        }
        match self.active_integrity_claim() {
            Some(IntegrityClaim::Verify)
                if movie.sealed
                    && self.cut().edge == 0
                    && self.save_state()? == movie.checkpoint => {}
            Some(_) => return Err(StateError::Refused),
            None => self.restore(&movie.checkpoint)?,
        }
        self.playback = Some(Playback {
            entries: movie.entries,
            cursor: 0,
        });
        Ok(())
    }

    /// Hand control back to live pads after ordinary playback.
    ///
    /// # Errors
    /// Verify requires leaving the claim before live pads can be used.
    pub fn stop_playback(&mut self) -> Result<(), EventError> {
        if self.active_integrity_claim() == Some(IntegrityClaim::Verify) {
            return Err(EventError::Refused);
        }
        self.playback = None;
        Ok(())
    }

    fn feed_playback(&mut self) -> Result<(), EventError> {
        let cut = self.cut();
        let verify = self.active_integrity_claim() == Some(IntegrityClaim::Verify);
        let Some(playback) = &mut self.playback else {
            return if verify {
                Err(EventError::Refused)
            } else {
                Ok(())
            };
        };
        let start = playback.cursor;
        let Some(entry) = playback.entries.get(start) else {
            return Ok(());
        };
        match entry.accepted.edge.cmp(&cut.edge) {
            Ordering::Less => return Err(EventError::Past),
            Ordering::Greater => return Ok(()),
            Ordering::Equal => {}
        }
        self.system
            .save(&mut self.recovery)
            .map_err(|_| EventError::Refused)?;
        for entry in playback.entries[start..]
            .iter()
            .take_while(|entry| entry.accepted == cut)
        {
            if let Err(error) = admit(&mut self.system, *entry) {
                self.system
                    .load(&mut self.recovery)
                    .map_err(|_| EventError::Refused)?;
                playback.cursor = start;
                return Err(error);
            }
            playback.cursor += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeSet;

    use sha2::{Digest, Sha256};
    use top_core::{
        cartridge::lynx::{
            Bank, BankKind, Eeprom, EepromChip, EepromOrg, Geometry, ResolveOptions, resolve,
        },
        lynx::LynxError,
    };

    use super::*;

    const EEPROM: LynxSaveStore = LynxSaveStore::Eeprom;
    const NVRAM: LynxSaveStore = LynxSaveStore::Nvram;

    fn store(code: &mut Vec<u8>, address: u16, value: u8) {
        let [lo, hi] = address.to_le_bytes();
        code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
    }

    fn fixture() -> Vec<u8> {
        let mut code = Vec::new();
        for (reg, value) in [(0xfd00, 126), (0xfd01, 0x18), (0xfd08, 104), (0xfd09, 0x9f)] {
            store(&mut code, reg, value);
        }
        // Poll the physical A contact. Each seat writes only when its pad is pressed.
        code.extend_from_slice(&[0xad, 0xb0, 0xfc, 0x29, 1, 0xf0, 0xf9]);
        store(&mut code, 0xfd22, 23);
        store(&mut code, 0xfcb3, 0x5a);
        store(&mut code, 0xfd8a, 0x10);
        // Enable writes, then send WRITE address 0 and data $A53C (C46 x16).
        for (command, len) in [(0b100_110000, 9), (0b101_000000_1010010100111100, 25)] {
            store(&mut code, 0xfd87, 3);
            store(&mut code, 0xfd87, 2);
            code.extend_from_slice(&[0xa2, 128, 0x9c, 0xb2, 0xfc, 0xca, 0xd0, 0xfa]);
            for bit in (0..len).rev() {
                store(
                    &mut code,
                    0xfd8b,
                    if command & (1 << bit) != 0 { 0x10 } else { 0 },
                );
                code.extend_from_slice(&[0x9c, 0xb2, 0xfc].repeat(4));
            }
        }
        store(&mut code, 0xfd87, 3);
        store(&mut code, 0xfd87, 2);
        code.extend_from_slice(&[0x80, 0xfe]);
        let [hi, lo] = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
        let mut object = vec![0x80, 8, 2, 0, hi, lo, b'B', b'S', b'9', b'3'];
        object.extend(code);
        object
    }

    #[derive(Default)]
    struct Sink(Option<u64>);

    impl AudioSink for Sink {
        fn push(&mut self, pcm: PcmBatch<'_>) {
            assert_eq!(pcm.rate, RATE);
            self.0 = av::audio_digest(pcm.first, pcm.frames);
        }
    }

    fn fixture_cart(image: &[u8]) -> Resolved<'_> {
        let mut geometry = Geometry::EMPTY;
        geometry.banks[2] = Bank {
            kind: BankKind::PersistentRam,
            blocks: 256,
            page_size: 32,
        };
        resolve(
            image,
            ResolveOptions {
                geometry: Some(geometry),
                eeprom: Some(Eeprom::Microwire(EepromChip::C46, EepromOrg::X16)),
                ..ResolveOptions::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn netplay_eight_seat_rollback_keeps_writes_in_the_guest() {
        let image = fixture();
        let cart = fixture_cart(&image);
        let sha256 = Sha256::digest(&image).into();
        let seats = LynxSeat::ALL.map(|_| LynxLinkSeatBoot {
            cart: &cart,
            image_sha256: sha256,
            config: LynxConfig::default(),
            boot: None,
            initial: LynxInitialSaves::default(),
        });
        let session = LynxLinkSession::boot(seats, LynxSeat::A, None, NonZeroU64::MIN).unwrap();
        let mut netplay = LynxNetplaySession::new(session, 1).unwrap();
        let opening = netplay.export_resync_state().unwrap();
        for seat in &LynxSeat::ALL[..7] {
            netplay
                .receive_input(*seat, 0, LynxNetplayInput::default())
                .unwrap();
        }
        let mut sink = Sink::default();
        assert_eq!(netplay.step_field(&mut sink).unwrap(), Some(0));
        assert_eq!(netplay.export_resync_state().unwrap(), opening);
        assert_eq!(netplay.confirmed_cut().0, 0);
        let h = LynxSeat::H;
        assert_eq!(
            netplay.receive_input(
                h,
                0,
                LynxNetplayInput {
                    buttons: 1,
                    ..LynxNetplayInput::default()
                }
            ),
            Ok(LynxNetplayOutcome::RolledBack { from_field: 0 })
        );
        assert_eq!(netplay.confirmed_cut().0, 1);
        let session = netplay.session();
        let guest = session.system.lynx_link_durable_snapshot(h).unwrap();
        for (store, written, prefix) in [
            (EEPROM, guest.eeprom, &[0x3c, 0xa5][..]),
            (NVRAM, guest.nvram, &[0x5a][..]),
        ] {
            let written = written.unwrap();
            assert!(written.starts_with(prefix));
            let persisted = session.persisted_save(h, store).unwrap();
            assert_ne!(written.as_ref(), persisted);
            assert_eq!(session.persisted_save(LynxSeat::A, store), Some(persisted));
        }
        assert!(
            session
                .system
                .lynx_link_durable_snapshot(LynxSeat::A)
                .is_none()
        );
        assert!(session.seats.iter().all(|host| host.staged.is_none()));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn lynx_link_eight_seat_split_restore_and_isolated_saves() {
        let image = fixture();
        let sha256 = Sha256::digest(&image).into();
        let cart = fixture_cart(&image);
        let boot = || LynxLinkSeatBoot {
            cart: &cart,
            image_sha256: sha256,
            config: LynxConfig::default(),
            boot: None,
            initial: LynxInitialSaves::default(),
        };
        let launch = |count, anchor| {
            LynxLinkSession::boot((0..count).map(|_| boot()), anchor, None, NonZeroU64::MIN)
                .unwrap()
        };
        let mut record = launch(8, LynxSeat::F);
        let mut names = BTreeSet::new();
        for seat in LynxSeat::ALL {
            for store in [EEPROM, NVRAM] {
                let name = record.save_filename(seat, store).unwrap();
                let suffix = match store {
                    EEPROM => ".e2p",
                    NVRAM => ".nvram",
                };
                if seat == LynxSeat::A {
                    assert_eq!(name.len(), "lynx-".len() + 64 + suffix.len());
                    assert!(name.ends_with(suffix));
                } else {
                    let qualified = alloc::format!("-link-{}{suffix}", seat.index() + 1);
                    assert!(name.ends_with(qualified.as_str()));
                }
                assert!(names.insert(name));
            }
        }
        assert_eq!(names.len(), 16);

        let mut sink = Sink::default();
        let cold = record.save_state().unwrap();
        record.begin_movie().unwrap();
        record
            .submit_contacts(LynxSeat::A, record.cut(), 1, false)
            .unwrap();
        record.run_frame(&mut sink).unwrap();
        let split = record.save_state().unwrap();
        let first = record.state_hash().unwrap();
        let first_av = record.digests.clone();
        assert_eq!(sink.0, first_av[0].aud1);
        assert_ne!(first_av[0].aud1, first_av[7].aud1);
        record
            .submit_contacts(LynxSeat::H, record.cut(), 1, false)
            .unwrap();
        record.run_frame(&mut sink).unwrap();
        let final_state = record.state_hash().unwrap();
        let final_av = record.digests.clone();
        let movie = record.finish_movie().unwrap().encode().unwrap();
        for seat in LynxSeat::ALL {
            for store in [EEPROM, NVRAM] {
                assert_eq!(
                    record.save_write(seat, store).is_some(),
                    matches!(seat, LynxSeat::A | LynxSeat::H),
                );
            }
        }
        let mut resumed = launch(8, LynxSeat::F);
        resumed.load_state(&split).unwrap();
        assert_eq!(resumed.state_hash().unwrap(), first);
        resumed
            .submit_contacts(LynxSeat::H, resumed.cut(), 1, false)
            .unwrap();
        resumed.run_frame(&mut sink).unwrap();
        assert_eq!(resumed.state_hash().unwrap(), final_state);
        assert_eq!(resumed.digests, final_av);
        assert!(resumed.save_write(LynxSeat::H, NVRAM).is_none());

        let mut playback = launch(8, LynxSeat::F);
        playback
            .start_playback(LynxLinkMovie::decode(&movie).unwrap())
            .unwrap();
        playback.set_audio_focus(LynxSeat::H).unwrap();
        playback
            .set_presentation(
                LynxSeat::F,
                LynxPresentation {
                    rotation: Rotation::Cw90,
                    ghosting: true,
                    backlight: false,
                    ..LynxPresentation::default()
                },
            )
            .unwrap();
        playback.run_frame(&mut sink).unwrap();
        assert_eq!(playback.state_hash().unwrap(), first);
        assert_eq!(playback.digests, first_av);
        assert_eq!(sink.0, first_av[7].aud1);
        playback.run_frame(&mut sink).unwrap();
        assert_eq!(playback.state_hash().unwrap(), final_state);
        assert_eq!(playback.digests, final_av);

        for (count, anchor) in [(7, LynxSeat::F), (8, LynxSeat::A)] {
            let mut other = launch(count, anchor);
            let before = other.state_hash().unwrap();
            assert_eq!(
                other.start_playback(LynxLinkMovie::decode(&movie).unwrap()),
                Err(StateError::Incompatible)
            );
            assert_eq!(other.state_hash().unwrap(), before);
        }
        let mut mismatched = LynxLinkMovie::decode(&movie).unwrap();
        mismatched.fingerprint[0] ^= 1;
        assert_eq!(
            resumed.start_playback(mismatched),
            Err(StateError::Incompatible)
        );
        assert_eq!(resumed.state_hash().unwrap(), final_state);
        let mut invalid_cut = movie;
        invalid_cut[MAGIC.len() + 1] = 2;
        assert!(matches!(
            LynxLinkMovie::decode(&invalid_cut),
            Err(StateError::Incompatible)
        ));

        // A speculative write never reaches the host; a retained batch remains
        // retryable even after the guest rewinds to the original blank image.
        let mut spec = launch(8, LynxSeat::F);
        spec.submit_contacts(LynxSeat::A, spec.cut(), 1, false)
            .unwrap();
        let opening = spec.state_hash().unwrap();
        spec.speculate_frame().unwrap();
        assert_eq!(spec.state_hash().unwrap(), opening);
        assert!(spec.save_write(LynxSeat::A, EEPROM).is_none());
        assert!(spec.save_write(LynxSeat::A, NVRAM).is_none());
        spec.run_frame(&mut sink).unwrap();
        spec.rewind(&cold).unwrap();
        for store in [EEPROM, NVRAM] {
            let batch = spec.save_write(LynxSeat::A, store).unwrap().clone();
            assert!(spec.acknowledge_save(LynxSeat::A, store, batch.id(), WriteAck::Incomplete));
            let retry = spec.save_write(LynxSeat::A, store).unwrap().clone();
            assert_eq!(retry.pages(), batch.pages());
            assert_ne!(retry.id(), batch.id());
            assert!(spec.acknowledge_save(LynxSeat::A, store, retry.id(), WriteAck::Complete));
            assert!(spec.save_write(LynxSeat::A, store).is_none());
        }
        assert_eq!(
            spec.persisted_save(LynxSeat::A, EEPROM).unwrap()[..2],
            [0x3c, 0xa5]
        );
        assert_eq!(spec.persisted_save(LynxSeat::A, NVRAM).unwrap()[0], 0x5a);

        let raw = vec![0x11; 65_536];
        let other_cart = resolve(&raw, ResolveOptions::default()).unwrap();
        let boots = LynxSeat::ALL.into_iter().map(|seat| {
            if seat == LynxSeat::F {
                boot()
            } else {
                LynxLinkSeatBoot {
                    cart: &other_cart,
                    ..boot()
                }
            }
        });
        assert!(matches!(
            LynxLinkSession::boot(
                boots,
                LynxSeat::A,
                Some(IntegrityClaim::Hardcore),
                NonZeroU64::MIN
            ),
            Err(LynxLinkLaunchError::Seat {
                seat: LynxSeat::F,
                error: LynxLaunchError::Machine(LynxError::ClaimRefused { .. }),
            })
        ));
    }
}

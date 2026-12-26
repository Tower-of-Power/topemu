// SPDX-License-Identifier: MPL-2.0
//! Host-side delivery for the common `ComLynx` cut (ADR-0027 §7).

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    Inspect, Observer, Rewind, RuleMatch, RunOutcome, Slot, SubmitError, System, av,
    cartridge::lynx::{BootMode, CatalogueStatus, Model, Resolved, Rotation, SaveWarning},
    lynx::{
        LYNX_HEIGHT, LYNX_WIDTH, Lynx, LynxBoot, LynxClaim, LynxConfig, LynxExt, LynxInput,
        LynxModel, check_lynx_claim,
        link::{LynxLink, LynxLinkMachine, LynxLinkOutput, LynxLinkPicture, LynxSeat},
    },
};
use top_host_api::{
    AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, DebugError, EnhancementClass,
    EventError, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, OptionValue,
    PcmBatch, PixelFormat, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl,
    RunOutcome as HostRunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource,
    StateToken, Time, VideoOut,
};
use top_state::{HashCache, Scratch, StateHash, xxh64};

use crate::{
    IntegrityClaim, IntegrityGate, LynxInitialSaves, LynxLaunchError, LynxManifestData,
    LynxPresentation, LynxSaveStore, SaveWrite, VerifyGate, VerifyHold, WriteAck,
    lynx::{CLAIM_HLE, LYNX_FRAME_CUT, LYNX_HLE_BOOT_KEY, parse_rotation},
    persistence::SaveRam,
    state::positional_error,
    system::stopped,
    verify::{check_fed, check_live, check_live_event, check_vacant, port_error},
};

mod netplay;
pub use netplay::{
    LynxNetplayError, LynxNetplayInput, LynxNetplayOutcome, LynxNetplaySession, LynxPeerIdentity,
};

const HZ: u32 = 48_000;
const LINK_HZ: NonZeroU64 = NonZeroU64::new(16_000_000).unwrap();
const NOMINAL_FPS: Ratio = ratio(200_000, 3_339);
const RATE: Ratio = Ratio {
    numerator: HZ as u64,
    denominator: NonZeroU64::MIN,
};
const SEATS: usize = LynxSeat::ALL.len();
const GRID_BG: u32 = 0x0010_1418;
const CLAIM_CHEATS: &str = "Cheats are machine-altering and refused under Atari Lynx claims.";

/// Option key selecting which `ComLynx` seat drives stereo audio output.
/// Accepts `"a"`..=`"h"` or `"next"` to cycle to the next active seat.
pub const LYNX_LINK_AUDIO_FOCUS_KEY: &str = "lynx.link.audio";
/// Pixel gap between adjacent cells in the composite `ComLynx` grid picture.
pub const LYNX_LINK_GRID_GAP: u32 = 8;

const LINK_CAPS: SessionCaps = SessionCaps {
    probe: false,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: match NonZeroU64::new(denominator) {
            Some(value) => value,
            None => NonZeroU64::MIN,
        },
    }
}

/// Stable option value (`"a"`..=`"h"`) identifying one `ComLynx` seat.
#[must_use]
pub const fn lynx_seat_key(seat: LynxSeat) -> &'static str {
    match seat {
        LynxSeat::A => "a",
        LynxSeat::B => "b",
        LynxSeat::C => "c",
        LynxSeat::D => "d",
        LynxSeat::E => "e",
        LynxSeat::F => "f",
        LynxSeat::G => "g",
        LynxSeat::H => "h",
    }
}

/// Human-readable label (`"Seat A"`..=`"Seat H"`) for one `ComLynx` seat.
#[must_use]
pub const fn lynx_seat_label(seat: LynxSeat) -> &'static str {
    match seat {
        LynxSeat::A => "Seat A",
        LynxSeat::B => "Seat B",
        LynxSeat::C => "Seat C",
        LynxSeat::D => "Seat D",
        LynxSeat::E => "Seat E",
        LynxSeat::F => "Seat F",
        LynxSeat::G => "Seat G",
        LynxSeat::H => "Seat H",
    }
}

/// Parse a seat key (`"a"`..=`"h"`, case-insensitive) into a [`LynxSeat`].
#[must_use]
pub fn parse_lynx_seat_key(value: &str) -> Option<LynxSeat> {
    if value.eq_ignore_ascii_case("a") {
        Some(LynxSeat::A)
    } else if value.eq_ignore_ascii_case("b") {
        Some(LynxSeat::B)
    } else if value.eq_ignore_ascii_case("c") {
        Some(LynxSeat::C)
    } else if value.eq_ignore_ascii_case("d") {
        Some(LynxSeat::D)
    } else if value.eq_ignore_ascii_case("e") {
        Some(LynxSeat::E)
    } else if value.eq_ignore_ascii_case("f") {
        Some(LynxSeat::F)
    } else if value.eq_ignore_ascii_case("g") {
        Some(LynxSeat::G)
    } else if value.eq_ignore_ascii_case("h") {
        Some(LynxSeat::H)
    } else {
        None
    }
}

/// Native presented rectangle of one `ComLynx` seat inside a composite grid picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxLinkSeatRect {
    pub seat: LynxSeat,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Deterministic grid arrangement for `2..=8` `ComLynx` seats respecting per-seat orientation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxLinkGridLayout {
    pub columns: u32,
    pub rows: u32,
    pub width: u32,
    pub height: u32,
    pub seats: Vec<LynxLinkSeatRect>,
}

/// Grid column count for `seat_count` `ComLynx` consoles (`2×1`, `2×2`, `3×2`, `4×2`).
#[must_use]
pub const fn lynx_link_grid_columns(seat_count: usize) -> u32 {
    match seat_count {
        0 | 1 => 1,
        2..=4 => 2,
        5 | 6 => 3,
        _ => 4,
    }
}

const fn rotation_size(rotation: Rotation) -> (u32, u32) {
    match rotation {
        Rotation::None => (160, 102),
        Rotation::Cw90 | Rotation::Ccw90 => (102, 160),
    }
}

/// Compute the pixel-exact tiled grid layout for `rotations`, sizing each
/// column and row to fit mixed landscape (`160×102`) and portrait (`102×160`) seats.
#[must_use]
pub fn lynx_link_grid_layout(rotations: &[Rotation]) -> LynxLinkGridLayout {
    let count = rotations.len().min(SEATS);
    if count == 0 {
        return LynxLinkGridLayout {
            columns: 1,
            rows: 1,
            width: 160,
            height: 102,
            seats: Vec::new(),
        };
    }
    let columns = lynx_link_grid_columns(count);
    let cols = usize::try_from(columns).unwrap_or(1).max(1);
    let rows = count.div_ceil(cols).max(1);
    let mut col_w = vec![0u32; cols];
    let mut row_h = vec![0u32; rows];
    let mut sizes = Vec::with_capacity(count);
    for (index, &rotation) in rotations.iter().take(count).enumerate() {
        let (w, h) = rotation_size(rotation);
        let col = index % cols;
        let row = index / cols;
        col_w[col] = col_w[col].max(w);
        row_h[row] = row_h[row].max(h);
        sizes.push((w, h));
    }
    let mut col_x = Vec::with_capacity(cols);
    let mut width = 0u32;
    for (col, &w) in col_w.iter().enumerate() {
        if col > 0 {
            width = width.saturating_add(LYNX_LINK_GRID_GAP);
        }
        col_x.push(width);
        width = width.saturating_add(w);
    }
    let mut row_y = Vec::with_capacity(rows);
    let mut height = 0u32;
    for (row, &h) in row_h.iter().enumerate() {
        if row > 0 {
            height = height.saturating_add(LYNX_LINK_GRID_GAP);
        }
        row_y.push(height);
        height = height.saturating_add(h);
    }
    let mut seats = Vec::with_capacity(count);
    for (index, (w, h)) in sizes.into_iter().enumerate() {
        let col = index % cols;
        let row = index / cols;
        seats.push(LynxLinkSeatRect {
            seat: LynxSeat::ALL[index],
            x: col_x[col] + (col_w[col] - w) / 2,
            y: row_y[row] + (row_h[row] - h) / 2,
            width: w,
            height: h,
        });
    }
    LynxLinkGridLayout {
        columns,
        rows: u32::try_from(rows).unwrap_or(1),
        width: width.max(1),
        height: height.max(1),
        seats,
    }
}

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
    manifest: LynxManifestData,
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

    fn confirm_restored(&mut self, system: &mut System<LynxLink>, seat: LynxSeat) {
        if let Some(snapshot) = system.lynx_link_durable_snapshot(seat) {
            for (save, image) in self.saves.iter_mut().zip([snapshot.eeprom, snapshot.nvram]) {
                if let Some(image) = image {
                    save.confirm(&image);
                }
            }
            self.staged = Some(snapshot.generation);
        } else {
            for save in &mut self.saves {
                save.reset_to_persisted();
            }
            self.staged = None;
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

/// Seat-qualified effects and presentation for an ordered `ComLynx` link.
pub struct LynxLinkSession {
    system: System<LynxLink>,
    recovery: Box<Slot<LynxLinkMachine>>,
    scratch: Box<Scratch<LynxLinkMachine>>,
    hash: HashCache,
    seats: Vec<Seat>,
    focus: LynxSeat,
    pcm: Vec<Pcm>,
    digests: Vec<LynxLinkDigests>,
    layout: LynxLinkGridLayout,
    pixels: Vec<u8>,
    info: CoreInfo,
    pad: [PortDevice; 1],
    schema: Vec<OptionDef>,
    gate: IntegrityGate,
    detached: bool,
    /// The player was told that a save is detached.
    detach_told: bool,
}

impl LynxLinkSession {
    /// Start a complete linked session after preflighting all seats.
    ///
    /// # Errors
    /// Refuses invalid topology, invalid media or saves, and unqualified claims.
    pub fn boot<'a, 'rom: 'a>(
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
                let is_bll = matches!(boot.cart.boot_mode(), BootMode::BllDirectLoad { .. });
                check_lynx_claim(core_claim(claim), is_bll)
                    .map_err(|error| seat_error(seat, LynxLaunchError::Machine(error)))?;
                if !is_bll && boot.boot.is_none() && boot.config.hle_boot {
                    return Err(seat_error(
                        seat,
                        LynxLaunchError::Integrity(DebugError::IntegrityOption(CLAIM_HLE)),
                    ));
                }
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
        let rotations: Vec<_> = seats
            .iter()
            .map(|seat| seat.presentation.rotation)
            .collect();
        let layout = lynx_link_grid_layout(&rotations);
        let mut session = Self {
            recovery: Box::new(system.slot()),
            system,
            scratch: Box::new(scratch),
            hash,
            seats,
            focus: LynxSeat::A,
            pcm: (0..count).map(|_| Pcm::default()).collect(),
            digests: vec![LynxLinkDigests::default(); count],
            layout,
            pixels: Vec::new(),
            info: CoreInfo {
                name: "TopEmu Atari Lynx ComLynx".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Atari Lynx".into()],
                content_types: ["lnx", "lyx", "o"].into_iter().map(String::from).collect(),
            },
            pad: [PortDevice {
                id: 1,
                label: "Atari Lynx controls".into(),
            }],
            schema: link_option_schema(count),
            gate: IntegrityGate::default(),
            detached: false,
            detach_told: false,
        };
        if let Some(claim) = claim {
            session
                .enter_integrity_claim(claim)
                .map_err(|error| seat_error(anchor, LynxLaunchError::Integrity(error)))?;
        }
        session.compose();
        Ok(session)
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    /// Digest of the layout of the saved state.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// Cold-boot media, firmware, durable and hardware identity values captured
    /// for `seat` at power-on for building a movie manifest.
    #[must_use]
    pub fn seat_manifest_data(&self, seat: LynxSeat) -> Option<&LynxManifestData> {
        Some(&self.seats.get(seat.index())?.manifest)
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        LINK_HZ
    }

    #[must_use]
    pub fn seat_count(&self) -> usize {
        self.seats.len()
    }

    #[must_use]
    pub const fn anchor(&self) -> LynxSeat {
        self.system.lynx_link_anchor()
    }

    #[must_use]
    pub const fn audio_focus(&self) -> LynxSeat {
        self.focus
    }

    /// Cycle audio focus to the next active seat, wrapping back to Seat A.
    pub fn cycle_audio_focus(&mut self) -> LynxSeat {
        let next = LynxSeat::ALL[(self.focus.index() + 1) % self.seats.len()];
        self.focus = next;
        next
    }

    /// Current composite grid layout reflecting each seat's active rotation.
    #[must_use]
    pub fn grid_layout(&self) -> LynxLinkGridLayout {
        let rotations: Vec<_> = self
            .seats
            .iter()
            .map(|seat| seat.presentation.rotation)
            .collect();
        lynx_link_grid_layout(&rotations)
    }

    /// Latest composite XRGB8888 grid frame spanning all active seats.
    #[must_use]
    pub fn composite_picture(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: self.layout.width,
            height: self.layout.height,
            pitch: self.layout.width.saturating_mul(4),
            format: PixelFormat::Xrgb8888,
            aspect: ratio(u64::from(self.layout.width), u64::from(self.layout.height)),
            field: None,
        }
    }

    fn compose(&mut self) {
        let layout = self.grid_layout();
        let total_w = usize::try_from(layout.width).unwrap_or(1);
        let total_h = usize::try_from(layout.height).unwrap_or(1);
        self.pixels.resize(total_w * total_h * 4, 0);
        let bg = GRID_BG.to_ne_bytes();
        for px in self.pixels.chunks_exact_mut(4) {
            px.copy_from_slice(&bg);
        }
        for &rect in &layout.seats {
            let Some(host) = self.seats.get(rect.seat.index()) else {
                continue;
            };
            let rx = usize::try_from(rect.x).unwrap_or(0);
            let ry = usize::try_from(rect.y).unwrap_or(0);
            let rw = usize::try_from(rect.width).unwrap_or(0);
            let rh = usize::try_from(rect.height).unwrap_or(0);
            let picture = self.system.lynx_link_picture(rect.seat);
            let flags = self.system.lynx_link_display_flags(rect.seat);
            let Some((picture, (flipped, _, lynx_ii))) = picture.zip(flags) else {
                for y in 0..rh {
                    let start = ((ry + y) * total_w + rx) * 4;
                    self.pixels[start..start + rw * 4].fill(0);
                }
                continue;
            };
            let black = lynx_ii && !host.presentation.backlight;
            for y in 0..rh {
                let row_offset = (ry + y) * total_w + rx;
                for x in 0..rw {
                    let [r, g, b] = if black {
                        [0; 3]
                    } else {
                        seat_pixel_rgb(
                            picture.pixels,
                            &host.response,
                            host.presentation,
                            flipped,
                            x,
                            y,
                        )
                    };
                    let word = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
                    let start = (row_offset + x) * 4;
                    self.pixels[start..start + 4].copy_from_slice(&word.to_ne_bytes());
                }
            }
        }
        self.layout = layout;
    }

    /// # Errors
    /// Refuses active cheats or requires a qualified cold boot on every seat.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if self.seats.iter().any(|seat| !seat.patches.is_empty()) {
            return Err(DebugError::IntegrityOption(CLAIM_CHEATS));
        }
        self.gate.check_entry(self.cut().edge)?;
        if self.seats.iter().any(|seat| !seat.stock || seat.informed) {
            return Err(DebugError::Refused);
        }
        crate::execution::check_session(self, claim)?;
        self.gate.enter(claim);
        Ok(())
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.gate.active_claim()
    }

    pub fn leave_integrity_claim(&mut self) {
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
        let resized = host.presentation.rotation != presentation.rotation;
        host.presentation = presentation;
        if resized {
            self.compose();
        }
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
        Some(seat_pixel_rgb(
            picture.pixels,
            &host.response,
            host.presentation,
            flipped,
            x,
            y,
        ))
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
        check_live(self.active_integrity_claim())?;
        self.accept_pad(seat, at, buttons)
    }

    /// [`Self::submit_pad`] for the player or for a movie.
    fn accept_pad(&mut self, seat: LynxSeat, at: Time, buttons: u16) -> Result<(), EventError> {
        let presentation = self.presentation(seat).ok_or(EventError::Unsupported)?;
        let (flipped, left_hand, _) = self
            .system
            .lynx_link_display_flags(seat)
            .ok_or(EventError::Unsupported)?;
        let (buttons, pause) = map_pad(presentation, buttons, flipped, left_hand);
        submit_input(
            &mut self.system,
            seat,
            at,
            LynxInput::Pad { buttons, pause },
        )
    }

    /// Submit physical pad contacts before Suzy's LEFTHAND wiring.
    ///
    /// # Errors
    /// Refuses claims, missing seats and invalid or full input queues.
    pub fn submit_contacts(
        &mut self,
        seat: LynxSeat,
        at: Time,
        buttons: u8,
        pause: bool,
    ) -> Result<(), EventError> {
        check_live(self.active_integrity_claim())?;
        submit_input(
            &mut self.system,
            seat,
            at,
            LynxInput::Pad { buttons, pause },
        )
    }

    /// Run to the anchor's selected exclusive cut and deliver the focused PCM.
    ///
    /// # Errors
    /// Refuses invalid machine cuts.
    pub fn run_frame(&mut self, sink: &mut impl AudioSink) -> Result<Time, EventError> {
        self.run_frame_into(Some(sink))
    }

    fn run_frame_into(&mut self, sink: Option<&mut dyn AudioSink>) -> Result<Time, EventError> {
        let end = self.advance(true).map_err(|_| EventError::Refused)?;
        self.update_digests();
        if !self.detached && self.active_integrity_claim() != Some(IntegrityClaim::Verify) {
            for (seat, host) in LynxSeat::ALL.into_iter().zip(&mut self.seats) {
                host.stage(&mut self.system, seat);
            }
        }
        if let Some(sink) = sink {
            self.deliver_pcm(sink);
        }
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

    fn deliver_pcm(&self, sink: &mut dyn AudioSink) {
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

    /// The notice that cartridge storage is no longer written, once per session.
    pub fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        if self.detach_told
            || !self.detached
            || !LynxSeat::ALL.into_iter().any(|seat| {
                [LynxSaveStore::Eeprom, LynxSaveStore::Nvram]
                    .into_iter()
                    .any(|store| {
                        self.persisted_save(seat, store)
                            .is_some_and(|bytes| !bytes.is_empty())
                    })
            })
        {
            return None;
        }
        self.detach_told = true;
        Some(crate::save_notice::detached(self.cut()))
    }

    /// Restore a prior checkpoint from this launch while keeping saves attached
    /// and aligning host save images with the restored cut.
    ///
    /// # Errors
    /// Refuses claims and incompatible or corrupt checkpoints.
    pub fn rewind(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.check_edit().map_err(|_| StateError::Refused)?;
        self.restore_with(bytes, false)?;
        if !self.detached && self.active_integrity_claim() != Some(IntegrityClaim::Verify) {
            for (seat, host) in LynxSeat::ALL.into_iter().zip(&mut self.seats) {
                host.confirm_restored(&mut self.system, seat);
            }
        }
        Ok(())
    }

    fn restore(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.restore_with(bytes, true)
    }

    fn restore_with(&mut self, bytes: &[u8], detach: bool) -> Result<(), StateError> {
        self.system
            .lynx_link_decode(bytes, &mut self.scratch)
            .map_err(positional_error)?;
        if detach {
            self.detached = true;
        }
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
        self.gate.check().map_err(|_| DebugError::Refused)
    }
}

fn link_option_schema(count: usize) -> Vec<OptionDef> {
    let values = LynxSeat::ALL
        .into_iter()
        .take(count)
        .map(|seat| OptionValue {
            key: lynx_seat_key(seat).into(),
            label: lynx_seat_label(seat).into(),
        })
        .collect();
    vec![OptionDef {
        key: LYNX_LINK_AUDIO_FOCUS_KEY.into(),
        label: "Audio focus".into(),
        description: "Choose the ComLynx seat heard through stereo output.".into(),
        category: None,
        values,
        default: "a".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
    }]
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
    let model_compatible = boot
        .cart
        .required_model()
        .is_none_or(|required| required == model);
    let stock = verified
        && !machine.lynx_bll_active()
        && !machine.lynx_hle_active()
        && machine.lynx_stock_boot()
        && model_compatible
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
    let manifest = LynxManifestData::capture(
        &machine,
        boot.cart,
        boot.config,
        verified,
        model_compatible,
        boot.initial,
    );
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
        manifest,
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

fn seat_pixel_rgb(
    pixels: &[u8],
    response: &[[u16; 3]],
    presentation: LynxPresentation,
    flipped: bool,
    x: usize,
    y: usize,
) -> [u8; 3] {
    let (x, y) = match presentation.rotation {
        Rotation::None => (x, y),
        Rotation::Cw90 => (y, LYNX_HEIGHT - 1 - x),
        Rotation::Ccw90 => (LYNX_WIDTH - 1 - y, x),
    };
    let (x, y) = if presentation.follow_flip && flipped {
        (LYNX_WIDTH - 1 - x, LYNX_HEIGHT - 1 - y)
    } else {
        (x, y)
    };
    let i = y * LYNX_WIDTH + x;
    let rgb = response.get(i).map_or_else(
        || panel_rgb(&pixels[2 * i..2 * i + 2]),
        |channels| channels.map(|channel| channel >> 8),
    );
    rgb.map(|channel| channel.to_le_bytes()[0])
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

impl LynxLinkSession {
    /// An event from the player or from a movie, once its source is admitted.
    fn accept_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let cut = self.cut();
        let at = ev.at.unwrap_or(cut);
        match ev.kind {
            HostEventKind::Pad { port, buttons } => {
                let seat = usize::try_from(port)
                    .ok()
                    .filter(|&index| index < self.seats.len())
                    .map(|index| LynxSeat::ALL[index])
                    .ok_or(EventError::Unsupported)?;
                self.accept_pad(seat, at, buttons)
            }
            HostEventKind::Option { key, value } if at == cut => {
                if key == LYNX_LINK_AUDIO_FOCUS_KEY {
                    if value == "next" {
                        self.cycle_audio_focus();
                        return Ok(());
                    }
                    if value == "prev" {
                        let count = self.seats.len();
                        self.focus = LynxSeat::ALL[(self.focus.index() + count - 1) % count];
                        return Ok(());
                    }
                    let seat = parse_lynx_seat_key(&value).ok_or(EventError::Unsupported)?;
                    return self.set_audio_focus(seat);
                }
                if let Some(suffix) = key.strip_prefix("lynx.link.rotation.") {
                    let seat = parse_lynx_seat_key(suffix).ok_or(EventError::Unsupported)?;
                    let rotation = parse_rotation(&value).ok_or(EventError::Unsupported)?;
                    let mut presentation =
                        self.presentation(seat).ok_or(EventError::Unsupported)?;
                    presentation.rotation = rotation;
                    return self.set_presentation(seat, presentation);
                }
                Err(EventError::Unsupported)
            }
            _ => Err(EventError::Unsupported),
        }
    }
}

impl VerifyGate for LynxLinkSession {
    fn enter_verify(&mut self) -> Result<VerifyHold, DebugError> {
        check_vacant(self.active_integrity_claim())?;
        self.enter_integrity_claim(IntegrityClaim::Verify)?;
        Ok(VerifyHold::mint())
    }

    fn feed_verified(&mut self, _: &VerifyHold, event: HostEvent) -> Result<(), EventError> {
        check_fed(self.active_integrity_claim())?;
        match event.kind {
            HostEventKind::PortDevice { port, device } => {
                PortSet::set_device(self, port, device).map_err(port_error)
            }
            _ => self.accept_event(event),
        }
    }

    fn leave_verify(&mut self, _: VerifyHold) {
        self.leave_integrity_claim();
    }

    fn holds_verify(&self) -> bool {
        self.active_integrity_claim() == Some(IntegrityClaim::Verify)
    }
}

impl CoreSession for LynxLinkSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &LINK_CAPS
    }

    fn av_info(&self) -> AvInfo {
        let picture = self.composite_picture();
        AvInfo {
            width: picture.width,
            height: picture.height,
            max_width: picture.width.max(160),
            max_height: picture.height.max(160),
            aspect: picture.aspect,
            fps: NOMINAL_FPS,
            sample_rate: RATE,
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }

    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        check_live_event(self.active_integrity_claim(), &ev.kind, &[])?;
        self.accept_event(ev)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> HostRunOutcome {
        out.video = VideoOut::None;
        let sink: Option<&mut dyn AudioSink> = if ctl.audio { Some(out.audio) } else { None };
        if self.run_frame_into(sink).is_err() {
            let cut = self.cut();
            return HostRunOutcome::Stopped(stopped(cut, cut));
        }
        if ctl.video {
            self.compose();
            out.video = VideoOut::Software(self.composite_picture());
        }
        HostRunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        _ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&LynxLinkSession::save_state(self)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, _ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        LynxLinkSession::load_state(self, bytes)?;
        self.compose();
        Ok(())
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, _kind: ResetKind) -> Result<(), EventError> {
        Err(EventError::Unsupported)
    }

    fn integrity(&self) -> IntegrityReport {
        if self.seats.iter().any(|seat| seat.manifest.hle_boot) {
            IntegrityReport {
                options: vec![(LYNX_HLE_BOOT_KEY.into(), "on".into())],
                hacks: Vec::new(),
                enhancements: vec![EnhancementClass::MachineAltering],
            }
        } else {
            IntegrityReport::default()
        }
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl PortSet for LynxLinkSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if usize::try_from(port).is_ok_and(|index| index < self.seats.len()) {
            &self.pad
        } else {
            &[]
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        usize::try_from(port)
            .ok()
            .filter(|&index| index < self.seats.len())
            .map(|_| 1)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl OptionSet for LynxLinkSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.schema
    }

    fn value(&self, key: &str) -> Option<&str> {
        (key == LYNX_LINK_AUDIO_FOCUS_KEY).then_some(lynx_seat_key(self.focus))
    }
}

impl MemoryMap for LynxLinkSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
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
        for (command, len) in [(0b100_110000, 9), (0b1_0100_0000_1010_0101_0011_1100, 25)] {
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
        let mut session = LynxLinkSession::boot(seats, LynxSeat::A, None, NonZeroU64::MIN).unwrap();
        let peer = session.netplay_identity().unwrap();
        let mut netplay = LynxNetplaySession::new(session, &[peer], 1).unwrap();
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
    fn verify_takes_its_input_from_the_movie_only() {
        let image = fixture();
        let cart = fixture_cart(&image);
        let seats = [LynxSeat::A, LynxSeat::B].map(|_| LynxLinkSeatBoot {
            cart: &cart,
            image_sha256: Sha256::digest(&image).into(),
            config: LynxConfig::default(),
            boot: None,
            initial: LynxInitialSaves::default(),
        });
        let mut session = LynxLinkSession::boot(seats, LynxSeat::A, None, NonZeroU64::MIN).unwrap();
        // The synthetic cartridge is not a verified one.
        assert!(session.enter_verify().is_err());
        session.gate.enter(IntegrityClaim::Verify);
        for seat in [LynxSeat::A, LynxSeat::B] {
            let cut = session.cut();
            assert_eq!(session.submit_pad(seat, cut, 1), Err(EventError::Refused));
            assert_eq!(
                session.submit_contacts(seat, cut, 1, false),
                Err(EventError::Refused)
            );
        }
        let input = HostEventKind::Pad {
            port: 1,
            buttons: 1,
        };
        crate::verify::proof::only_the_movie_reaches(
            &mut session,
            VerifyHold::mint(),
            &input,
            false,
        );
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

        // A speculative write never reaches the host; a retained batch remains
        // retryable even after an external state load detaches the session.
        let mut spec = launch(8, LynxSeat::F);
        spec.submit_contacts(LynxSeat::A, spec.cut(), 1, false)
            .unwrap();
        let opening = spec.state_hash().unwrap();
        spec.speculate_frame().unwrap();
        assert_eq!(spec.state_hash().unwrap(), opening);
        assert!(spec.save_write(LynxSeat::A, EEPROM).is_none());
        assert!(spec.save_write(LynxSeat::A, NVRAM).is_none());
        spec.run_frame(&mut sink).unwrap();
        spec.load_state(&cold).unwrap();
        assert!(spec.take_save_notice().is_some());
        assert!(spec.take_save_notice().is_none());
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

        // Rewind stays attached, writes the restored images, and keeps saving.
        let mut rew = launch(2, LynxSeat::A);
        let cold_pair = rew.save_state().unwrap();
        let initial_e2p = rew.persisted_save(LynxSeat::A, EEPROM).unwrap().to_vec();
        let initial_nvram = rew.persisted_save(LynxSeat::A, NVRAM).unwrap().to_vec();
        let mut e2p_image = initial_e2p.clone();
        let mut nvram_image = initial_nvram.clone();
        let flush = |session: &mut LynxLinkSession, store, target: &mut Vec<u8>| {
            if let Some(write) = session.save_write(LynxSeat::A, store).cloned() {
                let mut image = session.persisted_save(LynxSeat::A, store).unwrap().to_vec();
                for page in write.pages() {
                    image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
                }
                *target = image;
                assert!(session.acknowledge_save(
                    LynxSeat::A,
                    store,
                    write.id(),
                    WriteAck::Complete
                ));
            }
        };
        rew.submit_contacts(LynxSeat::A, rew.cut(), 1, false)
            .unwrap();
        rew.run_frame(&mut sink).unwrap();
        flush(&mut rew, EEPROM, &mut e2p_image);
        flush(&mut rew, NVRAM, &mut nvram_image);
        assert_eq!(e2p_image[..2], [0x3c, 0xa5]);
        assert_eq!(nvram_image[0], 0x5a);
        let saved_pair = rew.save_state().unwrap();

        rew.rewind(&cold_pair).unwrap();
        assert!(rew.take_save_notice().is_none());
        flush(&mut rew, EEPROM, &mut e2p_image);
        flush(&mut rew, NVRAM, &mut nvram_image);
        assert_eq!(e2p_image, initial_e2p);
        assert_eq!(nvram_image, initial_nvram);

        rew.submit_contacts(LynxSeat::A, rew.cut(), 1, false)
            .unwrap();
        rew.run_frame(&mut sink).unwrap();
        flush(&mut rew, EEPROM, &mut e2p_image);
        flush(&mut rew, NVRAM, &mut nvram_image);
        assert_eq!(e2p_image[..2], [0x3c, 0xa5]);
        assert_eq!(nvram_image[0], 0x5a);

        rew.load_state(&saved_pair).unwrap();
        assert!(rew.take_save_notice().is_some());
        assert!(rew.take_save_notice().is_none());
        rew.run_frame(&mut sink).unwrap();
        assert!(rew.save_write(LynxSeat::A, EEPROM).is_none());
        assert!(rew.save_write(LynxSeat::A, NVRAM).is_none());

        // Rewind while offers are in flight: after they ack, the next offers restore disk.
        let mut inflight = launch(2, LynxSeat::A);
        let cold_inflight = inflight.save_state().unwrap();
        inflight
            .submit_contacts(LynxSeat::A, inflight.cut(), 1, false)
            .unwrap();
        inflight.run_frame(&mut sink).unwrap();
        let e2p_id = inflight.save_write(LynxSeat::A, EEPROM).unwrap().id();
        let nvram_id = inflight.save_write(LynxSeat::A, NVRAM).unwrap().id();
        inflight.rewind(&cold_inflight).unwrap();
        assert!(inflight.take_save_notice().is_none());
        assert!(inflight.acknowledge_save(LynxSeat::A, EEPROM, e2p_id, WriteAck::Complete));
        assert!(inflight.acknowledge_save(LynxSeat::A, NVRAM, nvram_id, WriteAck::Complete));
        flush(&mut inflight, EEPROM, &mut e2p_image);
        flush(&mut inflight, NVRAM, &mut nvram_image);
        assert_eq!(e2p_image, initial_e2p);
        assert_eq!(nvram_image, initial_nvram);
        assert!(inflight.save_write(LynxSeat::A, EEPROM).is_none());
        assert!(inflight.save_write(LynxSeat::A, NVRAM).is_none());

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

    #[test]
    fn lynx_link_grid_layout_covers_two_to_eight_seats_and_mixed_rotations() {
        // 2 landscape seats -> 2x1 side-by-side.
        let pair = lynx_link_grid_layout(&[Rotation::None, Rotation::None]);
        assert_eq!((pair.columns, pair.rows), (2, 1));
        assert_eq!((pair.width, pair.height), (328, 102));
        assert_eq!(pair.seats[0].x, 0);
        assert_eq!(pair.seats[1].x, 168);

        // 4 portrait seats -> 2x2 grid respecting 102x160 orientation.
        let quad = lynx_link_grid_layout(&[Rotation::Cw90; 4]);
        assert_eq!((quad.columns, quad.rows), (2, 2));
        assert_eq!((quad.width, quad.height), (212, 328));
        assert_eq!((quad.seats[3].x, quad.seats[3].y), (110, 168));
        assert_eq!((quad.seats[3].width, quad.seats[3].height), (102, 160));

        // 8 seats -> 4x2 grid with mixed landscape and portrait centered in cells.
        let mixed = lynx_link_grid_layout(&[
            Rotation::None,
            Rotation::Cw90,
            Rotation::Ccw90,
            Rotation::None,
            Rotation::None,
            Rotation::None,
            Rotation::Cw90,
            Rotation::None,
        ]);
        assert_eq!((mixed.columns, mixed.rows), (4, 2));
        assert_eq!(mixed.seats.len(), 8);
        for rect in &mixed.seats {
            assert!(rect.x + rect.width <= mixed.width);
            assert!(rect.y + rect.height <= mixed.height);
        }
        // Seat A (160x102) in row 0 (height 160 due to Seat B portrait) is vertically centered.
        assert_eq!(mixed.seats[0].y, (160 - 102) / 2);
        // Seat B (102x160) in col 1 (width 160 due to Seat F landscape) is horizontally centered.
        assert_eq!(mixed.seats[1].x, 160 + LYNX_LINK_GRID_GAP + (160 - 102) / 2);
    }

    #[test]
    fn lynx_link_core_session_cycles_audio_focus_without_changing_digests() {
        use top_host_api::{Effect, EffectSink, ExecutionPhase};

        struct DiscardEffects;
        impl EffectSink for DiscardEffects {
            fn stage(&mut self, _: Effect) {}
        }

        let image = fixture();
        let sha256 = Sha256::digest(&image).into();
        let cart = resolve(&image, ResolveOptions::default()).unwrap();
        let make = || {
            let boots = (0..3).map(|_| LynxLinkSeatBoot {
                cart: &cart,
                image_sha256: sha256,
                config: LynxConfig::default(),
                boot: None,
                initial: LynxInitialSaves::default(),
            });
            LynxLinkSession::boot(boots, LynxSeat::A, None, NonZeroU64::MIN).unwrap()
        };

        let mut baseline = make();
        let mut cycled = make();
        assert_eq!(cycled.audio_focus(), LynxSeat::A);
        cycled
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: LYNX_LINK_AUDIO_FOCUS_KEY.into(),
                    value: "next".into(),
                },
            })
            .unwrap();
        assert_eq!(cycled.audio_focus(), LynxSeat::B);
        cycled
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: LYNX_LINK_AUDIO_FOCUS_KEY.into(),
                    value: "next".into(),
                },
            })
            .unwrap();
        assert_eq!(cycled.audio_focus(), LynxSeat::C);
        cycled
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: LYNX_LINK_AUDIO_FOCUS_KEY.into(),
                    value: "next".into(),
                },
            })
            .unwrap();
        assert_eq!(cycled.audio_focus(), LynxSeat::A);
        cycled
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: LYNX_LINK_AUDIO_FOCUS_KEY.into(),
                    value: "prev".into(),
                },
            })
            .unwrap();
        assert_eq!(cycled.audio_focus(), LynxSeat::C);

        let ctl = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let mut sink_a = Sink::default();
        let mut sink_c = Sink::default();
        let mut effects = DiscardEffects;
        {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut sink_a,
                effects: &mut effects,
            };
            assert_eq!(
                CoreSession::run_frame(&mut baseline, ctl, &mut out),
                HostRunOutcome::FrameDone
            );
            assert!(
                matches!(out.video, VideoOut::Software(frame) if frame.width == 328 && frame.height == 212)
            );
        }
        {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut sink_c,
                effects: &mut effects,
            };
            assert_eq!(
                CoreSession::run_frame(&mut cycled, ctl, &mut out),
                HostRunOutcome::FrameDone
            );
        }
        assert_eq!(baseline.digests, cycled.digests);
        assert_eq!(sink_a.0, baseline.digests(LynxSeat::A).unwrap().aud1);
        assert_eq!(sink_c.0, cycled.digests(LynxSeat::C).unwrap().aud1);
    }

    #[test]
    fn lynx_link_claims_refuse_active_cheats_on_entry_and_while_held() {
        let image = fixture();
        let sha256 = Sha256::digest(&image).into();
        let cart = resolve(&image, ResolveOptions::default()).unwrap();
        let make = || {
            let boots = (0..2).map(|_| LynxLinkSeatBoot {
                cart: &cart,
                image_sha256: sha256,
                config: LynxConfig::default(),
                boot: None,
                initial: LynxInitialSaves::default(),
            });
            LynxLinkSession::boot(boots, LynxSeat::A, None, NonZeroU64::MIN).unwrap()
        };
        let patch = top_cheats::Patch::RamByte {
            address: 0xfe00,
            value: 1,
        };
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            // Active cheat on any seat refuses entry with the named IntegrityOption.
            let mut cheated = make();
            cheated
                .set_patches(LynxSeat::B, top_cheats::Patches::from_patches([patch]))
                .unwrap();
            assert_eq!(
                cheated.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(CLAIM_CHEATS))
            );
            assert_eq!(cheated.active_integrity_claim(), None);

            // Clearing the cheat leaves the timeline tainted and refuses entry.
            cheated
                .set_patches(LynxSeat::B, top_cheats::Patches::new())
                .unwrap();
            assert_eq!(
                cheated.enter_integrity_claim(claim),
                Err(DebugError::IntegrityRequiresColdBoot)
            );
            assert_eq!(cheated.active_integrity_claim(), None);

            // Enabling a cheat while the claim is held is refused without dropping the claim.
            let mut held = make();
            held.gate.enter(claim);
            assert_eq!(
                held.set_patches(LynxSeat::B, top_cheats::Patches::from_patches([patch])),
                Err(DebugError::Refused)
            );
            assert!(held.seats[LynxSeat::B.index()].patches.is_empty());
            assert_eq!(held.active_integrity_claim(), Some(claim));
        }
    }

    #[test]
    fn lynx_link_hle_boot_runs_reports_enhancement_and_refuses_claims() {
        use top_host_api::{Effect, EffectSink, ExecutionPhase};

        struct DiscardEffects;
        impl EffectSink for DiscardEffects {
            fn stage(&mut self, _: Effect) {}
        }

        let code = [0xa9u8, 0x42, 0x85, 0x80, 0x80, 0xfe];
        let mut header = [0u8; 64];
        header[0..4].copy_from_slice(b"LYNX");
        header[4..6].copy_from_slice(&1024u16.to_le_bytes());
        header[8..10].copy_from_slice(&1u16.to_le_bytes());
        let mut bank0 = vec![0u8; 1024];
        bank0[0] = 0xff;
        bank0[0x00cb] = 0;
        bank0[0x00cc..0x00ce].copy_from_slice(&0x00d3u16.to_le_bytes());
        bank0[0x00ce] = 0x88;
        bank0[0x00cf..0x00d1].copy_from_slice(&0x0200u16.to_le_bytes());
        let len = u16::try_from(code.len()).unwrap();
        bank0[0x00d1..0x00d3].copy_from_slice(&len.to_le_bytes());
        bank0[0x00d3..0x00d3 + code.len()].copy_from_slice(&code);
        let mut image = header.to_vec();
        image.extend_from_slice(&bank0);

        let sha256 = Sha256::digest(&image).into();
        let cart = resolve(&image, ResolveOptions::default()).unwrap();
        let hle_cfg = LynxConfig {
            hle_boot: true,
            ..LynxConfig::default()
        };
        let make_boots = || {
            (0..2).map(|_| LynxLinkSeatBoot {
                cart: &cart,
                image_sha256: sha256,
                config: hle_cfg,
                boot: None,
                initial: LynxInitialSaves::default(),
            })
        };

        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert!(matches!(
                LynxLinkSession::boot(make_boots(), LynxSeat::A, Some(claim), NonZeroU64::MIN),
                Err(LynxLinkLaunchError::Seat {
                    seat: LynxSeat::A,
                    error: LynxLaunchError::Integrity(DebugError::IntegrityOption(_)),
                })
            ));
        }

        let mut link = LynxLinkSession::boot(make_boots(), LynxSeat::A, None, NonZeroU64::MIN)
            .expect("2-seat ComLynx HLE boot starts without lynx-boot");
        let report = link.integrity();
        assert!(
            report
                .enhancements
                .contains(&EnhancementClass::MachineAltering)
        );
        assert!(report.hacks.is_empty());
        assert_eq!(
            report
                .options
                .iter()
                .find(|(k, _)| k == LYNX_HLE_BOOT_KEY)
                .map(|(_, v)| v.as_str()),
            Some("on")
        );
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert_eq!(link.enter_integrity_claim(claim), Err(DebugError::Refused));
        }

        let mut sink = Sink::default();
        let mut effects = DiscardEffects;
        let ctl = RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut sink,
            effects: &mut effects,
        };
        assert_eq!(
            CoreSession::run_frame(&mut link, ctl, &mut out),
            HostRunOutcome::FrameDone
        );
    }
}

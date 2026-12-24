// SPDX-License-Identifier: MPL-2.0
//! Native Super Nintendo / Super Famicom session (`SnesSession`), wiring
//! `System<Snes>` for savestates (`Slot`, `Positional`, `File`), rewind,
//! run-ahead, movies, confirmed SRAM persistence, cheats (Game Genie + PAR),
//! rollback netplay, and ADR-0005 claim gates (`Verify`, `Hardcore`, `Ranked`).
//!
//! # Overview
//!
//! 1. **Field staging (`SnesAvStage`).** All field runs flow through `#882`'s
//!    [`SnesAvStage`] and integer-only 512-wide [`SnesPresentBuffer`]. External
//!    mid-field `File` restores call [`SnesAvStage::on_external_file_restore`],
//!    explicitly marking the first post-restore interval incomplete and
//!    omitting canonical `VID2`/`AUD1` digests without redrawing old pixels.
//! 2. **Confirmed SRAM persistence.** Battery-backed SRAM uses [`SnesSaveKey`]
//!    keyed by normalized PRG digest and SRAM geometry, separate from machine
//!    identity (board row, clocks, IPL). Only completed, retained,
//!    non-speculative fields confirm writes; run-ahead, speculative rollback,
//!    and `Verify` runs never publish durable bytes.
//! 3. **Cheats.** SNES Game Genie patches the 24-bit logical cartridge read
//!    (covering mirrors and DMA/HDMA reads). PAR and raw RAM codes apply once
//!    per field on the resolved board's declared writable subset (WRAM and its
//!    low-bank mirrors, plus SRAM when the board has it); other targets are
//!    explicitly refused as unsupported. Installing or applying cheats routes
//!    through the integrity gate and replay identity.
//! 4. **Claim gates (ADR-0005).** `Verify`, `Hardcore`, and `Ranked` require a
//!    clean cold boot, explicitly refuse [`IplIdentity::OpenIpl`], and refuse
//!    any machine-altering option or active cheat. `Hardcore` lookup hashes
//!    strictly the resolved normalized PRG image.
//! 5. **Debugger.** The session owns a [`SnesDebugSession`], which holds the
//!    machine and answers every probe request. A field with nothing armed runs
//!    with the no-op observer, on the same scheduler path as a session without
//!    a debugger. A stop inside a field keeps the staged picture and sound, and
//!    the next run completes that field. A stop on its last cut also publishes
//!    it. Predictions run without rules or logs, and are skipped while a tool
//!    observes. A debugger write counts as an outside write and ends a movie
//!    recording. A claim removes every tool and the probe itself.
//!
//! # References
//!
//! - `docs/adr/0028-snes-family.md` §§5–8 (field boundary, VID2, canonical
//!   audio, firmware/board rows/claims, content identity and continuation gates).
//! - `docs/adr/0005-presentation-enhancement-integrity.md` §§8–10.
//! - `crates/top-core/src/snes/video.rs` (`SnesAvStage`, `SnesPresentBuffer`).

use alloc::{boxed::Box, string::String, sync::Arc, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use sha2::{Digest, Sha256};
use top_core::{
    Slot, System,
    gb::{BootSource, GbPowerOnError},
    snes::{
        Board, BootError, BootMode, DebugRequest, IplIdentity, IplRequest, Machine, Memory,
        Msu1Source, RtcBootPolicy, RtcDirtyState, RtcPersistRecord, SNES_MAX_INTERLACED_HEIGHT,
        SNES_PRESENT_WIDTH, ST018_SRAM_BYTES, SgbBiosInput, SgbBiosSpec, SgbBootError,
        SgbComposition, Snes, SnesAvPrefix, SnesAvStage, SnesDebugExt, SnesExt, SnesField,
        SnesInputExt, SnesLogicalTarget, SnesMemoryWrite, SnesPresentBuffer, SnesPresentationInfo,
        SnesStateExt, St018FirmwareInput, StopOutcome, XBAND_KEYBOARD_QUEUE_CAP,
        XbandFirmwareInput, XbandFirmwareSpec, board::PowerOnPolicy, cart::Mapper,
    },
};
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, DebugError, EnhancementClass,
    EventError, ExecutionPhase, FieldInfo, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, OptionCategory,
    OptionDef, OptionSet, OptionValue, PcmBatch, PixelFormat, PortDevice, PortSet, Probe, Ratio,
    ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink,
    StateSource, StateToken, Time, VideoOut,
};
use top_state::file::{FillProfile, LoadReport};

use crate::{
    FrameDigests, HostedRewindPicture, IntegrityClaim, SnesDebugSession, hosted_rewind,
    state::Buffer, system::stopped,
};

mod movie;
mod netplay;
mod saves;
mod state;
#[cfg(test)]
mod tests;

pub use movie::{SnesInputEvent, SnesMovie, SnesMovieEntry, SnesMovieError};
pub use netplay::{
    SnesNetplayError, SnesNetplayInput, SnesNetplayMismatch, SnesNetplayOutcome, SnesNetplayPolicy,
    SnesNetplaySession, SnesPeerIdentity, SnesPort1Input, SnesPort2Input, SnesResyncReason,
};
pub use saves::SnesSaveKey;
pub use top_core::snes::{SnesGunInput, SnesMouseInput, SnesPeripheral};

/// Console region metadata and default video standard when board is Auto (read at boot).
pub const SNES_REGION_KEY: &str = "snes.region";
/// Named retail SNES board configuration (read at boot).
pub const SNES_BOARD_KEY: &str = "snes.board";
/// Run-ahead prediction depth in fields (`0`, `1`, `2`; refused under claims).
pub const SNES_RUN_AHEAD_KEY: &str = "snes.run_ahead";
/// Controller Port-1 attachment.
pub const SNES_PORT1_KEY: &str = "snes.port1";
/// Controller Port-2 attachment.
pub const SNES_PORT2_KEY: &str = "snes.port2";
/// Controller attachment options in physical port order.
pub const SNES_PORT_KEYS: [&str; 2] = [SNES_PORT1_KEY, SNES_PORT2_KEY];
/// S-SMP IPL boot ROM selection (`open-ipl` default or `stock-ipl`; read at boot).
pub const SNES_IPL_KEY: &str = "snes.ipl";
/// SNES XBAND disconnected Rockwell modem status (`on` default or `off`; HACK-0022, read at boot).
pub const SNES_XBAND_OFFLINE_MODEM_KEY: &str = "snes.xband_offline_modem";

/// Libretro-compatible Port device IDs for SNES.
pub const SNES_JOYPAD: u32 = 1;
pub const SNES_MULTITAP: u32 = 0x101;
pub const SNES_MOUSE: u32 = 2;
pub const SNES_XBAND_KEYBOARD: u32 = 0x103;
pub const SNES_SUPER_SCOPE: u32 = 0x104;
pub const SNES_JUSTIFIER: u32 = 0x204;
pub const SNES_DUAL_JUSTIFIER: u32 = 0x304;

const PERIPHERALS: [(SnesPeripheral, u32, &str, &str); 6] = [
    (SnesPeripheral::Pad, SNES_JOYPAD, "pad", "SNES Controller"),
    (SnesPeripheral::Mouse, SNES_MOUSE, "mouse", "SNES Mouse"),
    (
        SnesPeripheral::Multitap,
        SNES_MULTITAP,
        "multitap",
        "Super Multitap (Players 2–5)",
    ),
    (
        SnesPeripheral::SuperScope,
        SNES_SUPER_SCOPE,
        "super-scope",
        "Super Scope",
    ),
    (
        SnesPeripheral::Justifier,
        SNES_JUSTIFIER,
        "justifier",
        "Justifier",
    ),
    (
        SnesPeripheral::DualJustifier,
        SNES_DUAL_JUSTIFIER,
        "dual-justifier",
        "Dual Justifier",
    ),
];

/// Parse an attachment option for physical port 1 or 2 (zero-based).
#[must_use]
pub fn snes_peripheral_from_option(port: usize, value: &str) -> Option<SnesPeripheral> {
    let count = match port {
        0 => 2,
        1 => PERIPHERALS.len(),
        _ => return None,
    };
    PERIPHERALS
        .iter()
        .take(count)
        .find(|row| row.2 == value)
        .map(|row| row.0)
}

fn peripheral_key(kind: SnesPeripheral) -> &'static str {
    PERIPHERALS
        .iter()
        .find(|row| row.0 == kind)
        .map_or("pad", |row| row.2)
}

fn port_devices() -> impl Iterator<Item = PortDevice> {
    PERIPHERALS.into_iter().map(|(_, id, _, label)| PortDevice {
        id,
        label: label.into(),
    })
}

fn port_option(port2: bool) -> OptionDef {
    let mut values: Vec<OptionValue> = PERIPHERALS
        .into_iter()
        .take(if port2 { 6 } else { 2 })
        .map(|(_, _, key, label)| OptionValue {
            key: key.into(),
            label: label.into(),
        })
        .collect();
    if port2 {
        values.push(OptionValue {
            key: "xband-keyboard".into(),
            label: "XBAND keyboard".into(),
        });
    }
    OptionDef {
        key: (if port2 { SNES_PORT2_KEY } else { SNES_PORT1_KEY }).into(),
        label: (if port2 { "Controller Port 2" } else { "Controller Port 1" }).into(),
        description: (if port2 {
            "Mouse: Ctrl+Shift+M captures or releases the pointer. Super Scope: left fires, right is Cursor, middle toggles Turbo, Enter pauses. Justifier: left fires and Enter starts. With Dual Justifier, right fires Pink and C starts Pink. XBAND keyboard: Port 2 serial keyboard for SNES XBAND; capture keyboard to type."
        } else {
            "Mouse: Ctrl+Shift+M captures or releases the pointer."
        }).into(),
        category: Some("controls".into()),
        values,
        default: "pad".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

const MAX_WIDTH: u32 = 512;
const MAX_HEIGHT: u32 = 478;
const NTSC_TICKS_PER_SECOND: NonZeroU64 = NonZeroU64::new(21_477_273).unwrap();
const PAL_TICKS_PER_SECOND: NonZeroU64 = NonZeroU64::new(21_281_370).unwrap();
const NTSC_FPS: Ratio = ratio(39_375_000, 655_171);
const PAL_FPS: Ratio = ratio(322_445, 6_448);
const ASPECT_4_3: Ratio = ratio(4, 3);
const PCM_RATE: Ratio = ratio(48_000, 1);

const CLAIM_OPEN_IPL: &str = "Open IPL is refused under Hardcore, Ranked, and Verify. Supply the verified 64-byte stock S-SMP IPL dump.";
const CLAIM_CHEATS: &str = "Cheats are refused under Hardcore, Ranked, and Verify.";
const CLAIM_MACHINE_ALTERING: &str =
    "Machine-altering options are refused under Hardcore, Ranked, and Verify.";

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

/// IPL firmware class as seen by integrity reports and claim gates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesFirmwareClass {
    StockIpl,
    OpenIpl,
}

impl SnesFirmwareClass {
    #[must_use]
    pub const fn from_ipl(ipl: IplIdentity) -> Self {
        match ipl {
            IplIdentity::StockIpl(_) => Self::StockIpl,
            IplIdentity::OpenIpl(_) => Self::OpenIpl,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StockIpl => "stock-ipl",
            Self::OpenIpl => "open-ipl",
        }
    }
}

/// Complete replay identity bound into movies and peer checks (ADR-0028 §8).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesReplayIdentity {
    pub machine_fingerprint: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema_digest: u64,
    pub board: Board,
    pub mapper: Mapper,
    pub ipl: IplIdentity,
    pub firmware: SnesFirmwareClass,
    pub power_seed: u64,
    pub power_profile: u8,
    pub normalized_media_sha256: [u8; 32],
    pub initial_sram_sha256: [u8; 32],
    pub rtc_boot: Option<RtcBootPolicy>,
    pub multitap_port2: bool,
    pub peripherals: [SnesPeripheral; 2],
    pub cheats_active: bool,
    pub machine_altering_active: bool,
}

/// Typed refusal returned by SNES cheat validation or installation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesCheatError {
    Decode(top_cheats::DecodeError),
    RefusedByClaim,
    NoSram,
    UnsupportedTarget { address: u32, reason: &'static str },
}

/// Boot parameters for constructing a [`SnesSession`].
pub struct SnesBoot<'a> {
    pub board: Board,
    pub mapper: Mapper,
    /// Normalized canonical PRG bytes (already resolved through D8).
    pub rom: Box<[u8]>,
    pub sram_len: usize,
    /// Whether SRAM is battery-backed and participates in confirmed persistence.
    pub battery_backed: bool,
    /// Initial persisted SRAM image loaded before first guest execution.
    pub initial_sram: Option<&'a [u8]>,
    pub power: PowerOnPolicy,
    pub instance: NonZeroU64,
    pub ipl: IplRequest<'a>,
    pub mode: BootMode,
    /// Physical controller attachments in port order at cold boot.
    pub peripherals: [SnesPeripheral; 2],
    /// Any machine-altering options active at boot (refused under claims).
    pub machine_altering_options: Vec<String>,
}

/// Boot parameters for constructing an SNES XBAND + game pass-through [`SnesSession`].
pub struct SnesXbandBoot<'a> {
    pub board: Board,
    pub xband_firmware: XbandFirmwareInput<'a>,
    /// Enable HACK-0022 disconnected Rockwell modem status (`$FB:C1BC`/`$FB:C196`).
    pub offline_modem: bool,
    /// Optional 64 KiB persisted XBAND SRAM image loaded before first guest execution.
    pub initial_xband_sram: Option<&'a [u8]>,
    pub game_mapper: Mapper,
    /// Normalized canonical game PRG bytes (already resolved through D8).
    pub game_rom: Box<[u8]>,
    pub game_sram_len: usize,
    pub game_battery_backed: bool,
    /// Optional persisted game SRAM image (separate from XBAND SRAM).
    pub initial_game_sram: Option<&'a [u8]>,
    pub power: PowerOnPolicy,
    pub instance: NonZeroU64,
    pub ipl: IplRequest<'a>,
    pub mode: BootMode,
    /// Physical controller attachments in port order at cold boot.
    pub peripherals: [SnesPeripheral; 2],
    /// Attach the Port 2 XBAND serial keyboard at cold boot.
    pub xband_keyboard_port2: bool,
    /// Any additional machine-altering options active at boot (refused under claims).
    pub machine_altering_options: Vec<String>,
}

/// Boot parameters for constructing an SNES Super Game Boy / SGB2 [`SnesSession`].
pub struct SnesSgbBoot<'a> {
    pub board: Board,
    pub bios: SgbBiosInput<'a>,
    pub gb_boot: BootSource,
    pub gb_rom: Box<[u8]>,
    /// Optional durable GB save image. `boot_with_sgb*` imports with
    /// `host_epoch: None` (deterministic); callers needing host RTC catch-up
    /// should pass `None` here and call [`SnesSession::import_sgb_save`].
    pub gb_save_ram: Option<&'a [u8]>,
    pub power: PowerOnPolicy,
    pub instance: NonZeroU64,
    pub ipl: IplRequest<'a>,
    pub mode: BootMode,
    /// Physical controller attachments in port order at cold boot.
    pub peripherals: [SnesPeripheral; 2],
    /// Any machine-altering options active at boot (refused under claims).
    pub machine_altering_options: Vec<String>,
}

/// Error constructing a [`SnesSession`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesBootError {
    Machine(BootError),
    InitialSram(top_core::StateError),
    InvalidPeripheral,
}

/// The picture of a rewind cut and how it was presented.
type StoredPicture = hosted_rewind::StoredPicture<(FieldInfo, SnesPresentationInfo)>;

struct Picture {
    present: SnesPresentBuffer,
    pixels: Vec<[u8; 4]>,
    width: u32,
    height: u32,
    info: Option<FieldInfo>,
    pres: Option<SnesPresentationInfo>,
}

impl Picture {
    fn new() -> Self {
        Self {
            present: SnesPresentBuffer::new(),
            pixels: vec![[0; 4]; SNES_PRESENT_WIDTH * SNES_MAX_INTERLACED_HEIGHT],
            width: MAX_WIDTH,
            height: 448,
            info: None,
            pres: None,
        }
    }

    fn clear(&mut self) {
        self.present.clear();
        self.pixels.fill([0; 4]);
        self.info = None;
        self.pres = None;
    }

    fn render(
        &mut self,
        field: &top_core::av::Field<'_>,
        overscan: bool,
        host_info: FieldInfo,
        mask: top_host_api::SnesPpuLayerMask,
        system: &System<Snes>,
    ) {
        let pres = self.present.present_field_with_layer_mask(
            field,
            overscan,
            crate::debug::snes_ppu::to_core_layer_mask(mask),
            system,
        );
        let h = usize::from(pres.height).min(SNES_MAX_INTERLACED_HEIGHT);
        // An interlaced field draws every second row. The other rows keep the
        // field before it, also when a rewind restored that one to `pixels`.
        let (first, step) = match pres.parity {
            top_core::av::Parity::Progressive => (0, 1),
            top_core::av::Parity::Even => (0, 2),
            top_core::av::Parity::Odd => (1, 2),
        };
        for y in (first..h).step_by(step) {
            if let Some(row) = self.present.row(y) {
                let dst = &mut self.pixels[y * SNES_PRESENT_WIDTH..(y + 1) * SNES_PRESENT_WIDTH];
                for (out, &[r, g, b]) in dst.iter_mut().zip(row.iter()) {
                    *out = u32::from_be_bytes([0, r, g, b]).to_ne_bytes();
                }
            }
        }
        self.width = u32::from(pres.width);
        self.height = u32::from(pres.height);
        self.info = Some(host_info);
        self.pres = Some(pres);
    }

    /// The picture for the rewind history, if the field that ends at `cut` drew it.
    fn store(&self, cut: Time) -> Option<StoredPicture> {
        let info = self.info.filter(|info| info.end == cut)?;
        let pixels = HostedRewindPicture::copy_of(&self.frame()?);
        Some(StoredPicture::new(Arc::new(pixels), (info, self.pres?)))
    }

    /// Show the picture of a rewind cut. A damaged picture loses only itself:
    /// the machine state is intact.
    fn restore(&mut self, stored: &StoredPicture) {
        let Ok(picture) = stored.pixels() else {
            return;
        };
        let shown = self.pixels.as_flattened_mut();
        if let Some(shown) = shown.get_mut(..picture.pixels.len()) {
            shown.copy_from_slice(&picture.pixels);
            self.width = picture.width;
            self.height = picture.height;
            self.info = Some(stored.about.0);
            self.pres = Some(stored.about.1);
        }
    }

    fn frame(&self) -> Option<FrameRef<'_>> {
        let field = self.info.as_ref()?;
        let row_count = usize::try_from(self.height).ok()?;
        let len = row_count.checked_mul(SNES_PRESENT_WIDTH)?;
        let slice = self.pixels.get(..len)?;
        Some(FrameRef {
            pixels: slice.as_flattened(),
            width: self.width,
            height: self.height,
            pitch: self.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT_4_3,
            field: Some(field),
        })
    }
}

struct Prediction {
    slot: Slot<Machine>,
    stage: SnesAvStage,
    picture: Picture,
}

/// Native Super Nintendo / Super Famicom session.
#[allow(clippy::struct_excessive_bools)] // Independent session gate and state flags.
pub struct SnesSession {
    /// The machine and the debugger that observes it.
    pub(crate) debug: SnesDebugSession,
    pub(crate) states: Box<state::States>,
    stage: SnesAvStage,
    picture: Picture,
    prediction: Option<Box<Prediction>>,
    run_ahead: Option<NonZeroU8>,
    pcm_scratch: Vec<[i16; 2]>,
    digests: Option<FrameDigests>,
    last_audio_complete: bool,
    pub(crate) next_index: u64,
    saves: Option<saves::SnesSaves>,
    sgb_saves: Option<saves::SgbSaves>,
    xband_saves: Option<saves::SnesSaves>,
    confirmed_rtc: Option<(RtcPersistRecord, RtcDirtyState)>,
    pending_rtc: Option<(RtcPersistRecord, u64)>,
    initial_sram_sha256: [u8; 32],
    identity: SnesReplayIdentity,
    movie: Option<SnesMovie>,
    pub(crate) claim: Option<IntegrityClaim>,
    pub(crate) cold_boot_invalidated: bool,
    outside_writes: u64,
    /// Debugger writes this session has already accounted for.
    debugger_writes: u64,
    cheats_active: bool,
    cheats: top_cheats::Patches,
    machine_altering_options: Vec<String>,
    option_categories: Vec<OptionCategory>,
    option_defs: Vec<OptionDef>,
    info: CoreInfo,
    caps: SessionCaps,
    port_devices: Vec<PortDevice>,
    profiling: Option<top_core::profile::Callbacks>,
    #[cfg(test)]
    test_claim_ipl_override: Option<IplIdentity>,
}

impl SnesSession {
    /// Construct and boot a native SNES session from normalized D8 media.
    ///
    /// # Errors
    /// Refuses missing/invalid stock IPL, ineligible `OpenIpl` for strict boot
    /// modes, invalid cartridge extents, or wrong-length initial SRAM.
    #[allow(clippy::result_large_err)]
    pub fn boot(boot: SnesBoot<'_>) -> Result<Self, SnesBootError> {
        Self::boot_with_rtc(boot, RtcBootPolicy::FactoryCold)
    }

    /// Construct a session from an explicit cold or persisted RTC seed.
    ///
    /// # Errors
    /// Refuses invalid firmware, cartridge extents, initial SRAM or clock seed.
    #[allow(clippy::result_large_err)]
    pub fn boot_with_rtc(
        mut boot: SnesBoot<'_>,
        rtc: RtcBootPolicy,
    ) -> Result<Self, SnesBootError> {
        let system = System::snes_boot_with_rtc(
            boot.board,
            boot.mapper,
            core::mem::take(&mut boot.rom),
            boot.sram_len,
            boot.power,
            boot.instance,
            boot.ipl,
            boot.mode,
            rtc,
        )
        .map_err(SnesBootError::Machine)?;
        Self::finish_boot(system, boot)
    }

    /// Construct and boot a native SNES session with an attached FXPAK MSU-1
    /// cartridge device bound to immutable host media (`cart.rs` §§4–8).
    ///
    /// # Errors
    /// Refuses incompatible board combinations, invalid MSU-1 manifests,
    /// missing/invalid IPL, invalid cartridge extents, or wrong-length initial SRAM.
    #[allow(clippy::result_large_err)]
    pub fn boot_with_msu1(
        mut boot: SnesBoot<'_>,
        msu1: Arc<dyn Msu1Source>,
    ) -> Result<Self, SnesBootError> {
        let system = System::snes_boot_with_msu1(
            boot.board,
            boot.mapper,
            core::mem::take(&mut boot.rom),
            boot.sram_len,
            msu1,
            boot.power,
            boot.instance,
            boot.ipl,
            boot.mode,
        )
        .map_err(SnesBootError::Machine)?;
        Self::finish_boot(system, boot)
    }

    /// Boot a resolved ST018 cartridge with explicitly supplied canonical firmware.
    ///
    /// # Errors
    /// Refuses incompatible board wiring, invalid firmware, IPL or initial SRAM.
    #[must_use = "boot returns the constructed session"]
    #[allow(clippy::result_large_err)]
    pub fn boot_with_st018(
        mut boot: SnesBoot<'_>,
        firmware: St018FirmwareInput<'_>,
    ) -> Result<Self, SnesBootError> {
        if boot.mapper != Mapper::St018 || boot.sram_len != ST018_SRAM_BYTES || !boot.battery_backed
        {
            return Err(SnesBootError::Machine(BootError::CartridgeExtent));
        }
        let system = System::snes_boot_with_st018(
            boot.board,
            core::mem::take(&mut boot.rom),
            firmware,
            boot.power,
            boot.instance,
            boot.ipl,
            boot.mode,
        )
        .map_err(SnesBootError::Machine)?;
        Self::finish_boot(system, boot)
    }

    /// Construct and boot a stock SNES XBAND + game pass-through session.
    ///
    /// # Errors
    /// Refuses missing/unrecognized XBAND firmware, incompatible game boards or
    /// extents, invalid IPL, or wrong-length initial XBAND/game SRAM.
    #[allow(clippy::result_large_err)]
    pub fn boot_with_xband(boot: SnesXbandBoot<'_>) -> Result<Self, SnesBootError> {
        let system = System::snes_boot_with_xband(
            boot.board,
            boot.xband_firmware,
            boot.offline_modem,
            boot.game_mapper,
            boot.game_rom,
            boot.game_sram_len,
            boot.power,
            boot.instance,
            boot.ipl,
            boot.mode,
        )
        .map_err(SnesBootError::Machine)?;
        Self::finish_xband_boot(
            system,
            boot.offline_modem,
            boot.initial_xband_sram,
            boot.game_battery_backed,
            boot.initial_game_sram,
            boot.peripherals,
            boot.xband_keyboard_port2,
            boot.machine_altering_options,
        )
    }

    /// Construct and boot an SNES XBAND + game session verified against an
    /// explicit firmware specification (for synthetic fixtures or custom builds).
    ///
    /// # Errors
    /// See [`Self::boot_with_xband`].
    #[allow(clippy::result_large_err)]
    pub fn boot_with_xband_spec(
        expected: &XbandFirmwareSpec,
        stock: bool,
        boot: SnesXbandBoot<'_>,
    ) -> Result<Self, SnesBootError> {
        let system = System::snes_boot_with_xband_spec(
            boot.board,
            expected,
            stock,
            boot.xband_firmware,
            boot.offline_modem,
            boot.game_mapper,
            boot.game_rom,
            boot.game_sram_len,
            boot.power,
            boot.instance,
            boot.ipl,
            boot.mode,
        )
        .map_err(SnesBootError::Machine)?;
        Self::finish_xband_boot(
            system,
            boot.offline_modem,
            boot.initial_xband_sram,
            boot.game_battery_backed,
            boot.initial_game_sram,
            boot.peripherals,
            boot.xband_keyboard_port2,
            boot.machine_altering_options,
        )
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn finish_xband_boot(
        mut system: System<Snes>,
        offline_modem: bool,
        initial_xband_sram: Option<&[u8]>,
        game_battery_backed: bool,
        initial_game_sram: Option<&[u8]>,
        peripherals: [SnesPeripheral; 2],
        xband_keyboard_port2: bool,
        mut machine_altering_options: Vec<String>,
    ) -> Result<Self, SnesBootError> {
        if let Some(sram) = initial_xband_sram {
            system
                .snes_xband_import_sram(sram)
                .map_err(SnesBootError::InitialSram)?;
        }
        if let Some(sram) = initial_game_sram {
            system
                .snes_import_initial_sram(sram)
                .map_err(SnesBootError::InitialSram)?;
        }
        for (port, kind) in peripherals.into_iter().enumerate() {
            if !system.snes_set_peripheral(port, kind) {
                return Err(SnesBootError::InvalidPeripheral);
            }
        }
        if xband_keyboard_port2 {
            let _ = system.snes_set_xband_keyboard(true);
        }
        if offline_modem {
            machine_altering_options.push(String::from("HACK-0022"));
        }
        let mut session = Self::from_system(system, game_battery_backed);
        session.machine_altering_options = machine_altering_options;
        session.refresh_identity();
        Ok(session)
    }

    #[allow(clippy::result_large_err)]
    fn finish_boot(mut system: System<Snes>, boot: SnesBoot<'_>) -> Result<Self, SnesBootError> {
        if let Some(sram) = boot.initial_sram {
            system
                .snes_import_initial_sram(sram)
                .map_err(SnesBootError::InitialSram)?;
        }
        for (port, kind) in boot.peripherals.into_iter().enumerate() {
            if !system.snes_set_peripheral(port, kind) {
                return Err(SnesBootError::InvalidPeripheral);
            }
        }
        let mut session = Self::from_system(system, boot.battery_backed);
        session.machine_altering_options = boot.machine_altering_options;
        session.refresh_identity();
        Ok(session)
    }

    /// Construct and boot a stock Super Game Boy / Super Game Boy 2 session.
    ///
    /// # Errors
    /// Refuses missing/invalid SNES SGB BIOS or GB boot ROM, invalid GB cart,
    /// invalid IPL, or invalid peripheral attachments.
    #[allow(clippy::result_large_err)]
    pub fn boot_with_sgb(boot: SnesSgbBoot<'_>) -> Result<Self, SnesBootError> {
        let system = System::snes_boot_with_sgb(
            boot.board,
            SgbComposition {
                bios: boot.bios,
                gb_boot: boot.gb_boot,
                gb_rom: boot.gb_rom,
                gb_save_ram: None,
            },
            boot.power,
            boot.instance,
            boot.ipl,
            boot.mode,
        )
        .map_err(SnesBootError::Machine)?;
        Self::finish_sgb_boot(
            system,
            boot.gb_save_ram,
            boot.peripherals,
            boot.machine_altering_options,
        )
    }

    /// Construct and boot an SGB session verified against an explicit SNES BIOS
    /// manifest specification (for synthetic fixtures without retail firmware).
    ///
    /// # Errors
    /// See [`Self::boot_with_sgb`].
    #[allow(clippy::result_large_err)]
    pub fn boot_with_sgb_spec(
        expected: &SgbBiosSpec,
        stock: bool,
        boot: SnesSgbBoot<'_>,
    ) -> Result<Self, SnesBootError> {
        let system = System::snes_boot_with_sgb_spec(
            boot.board,
            expected,
            stock,
            SgbComposition {
                bios: boot.bios,
                gb_boot: boot.gb_boot,
                gb_rom: boot.gb_rom,
                gb_save_ram: None,
            },
            boot.power,
            boot.instance,
            boot.ipl,
            boot.mode,
        )
        .map_err(SnesBootError::Machine)?;
        Self::finish_sgb_boot(
            system,
            boot.gb_save_ram,
            boot.peripherals,
            boot.machine_altering_options,
        )
    }

    #[allow(clippy::result_large_err)]
    fn finish_sgb_boot(
        mut system: System<Snes>,
        gb_save_ram: Option<&[u8]>,
        peripherals: [SnesPeripheral; 2],
        machine_altering_options: Vec<String>,
    ) -> Result<Self, SnesBootError> {
        for (port, kind) in peripherals.into_iter().enumerate() {
            if !system.snes_set_peripheral(port, kind) {
                return Err(SnesBootError::InvalidPeripheral);
            }
        }
        let battery_backed = system
            .snes_sgb_boot_identity()
            .is_some_and(|id| id.gb_cart_battery);
        let mut session = Self::from_system(system, battery_backed);
        if let Some(save) = gb_save_ram {
            session.import_sgb_save(save, None).map_err(|err| {
                SnesBootError::Machine(BootError::Sgb(SgbBootError::Gb(GbPowerOnError::Cart(err))))
            })?;
        }
        session.machine_altering_options = machine_altering_options;
        session.refresh_identity();
        Ok(session)
    }

    /// Capture the last retained RTC image for an asynchronous write.
    /// A forced capture also keeps elapsed fractional time at shutdown.
    #[must_use]
    pub fn rtc_write(&mut self, force: bool) -> Option<(RtcPersistRecord, u64)> {
        let (record, dirty) = self.confirmed_rtc?;
        if !dirty.dirty && !force {
            return None;
        }
        let write = (record, dirty.generation);
        self.pending_rtc = Some(write);
        Some(write)
    }

    /// Acknowledge a successful durable write of the captured generation.
    pub fn confirm_rtc_flushed(&mut self, generation: u64) {
        let Some((written, pending)) = self.pending_rtc else {
            return;
        };
        if generation != pending {
            return;
        }
        self.pending_rtc = None;
        if let Some((record, dirty)) = &mut self.confirmed_rtc
            && record.nibbles == written.nibbles
            && dirty.generation == generation
        {
            dirty.dirty = false;
        }
        // State loading and rewind can restore an older generation on a new
        // timeline. Only acknowledge the live clock if its registers agree.
        if self
            .debug
            .system
            .snes_rtc_persistence()
            .is_some_and(|(record, _)| record.nibbles == written.nibbles)
        {
            self.debug.system.snes_confirm_rtc_flushed(generation);
        }
    }

    /// Wrap an already constructed `System<Snes>` in a native session.
    #[must_use]
    pub fn from_system(system: System<Snes>, battery_backed: bool) -> Self {
        let (initial_sram_sha256, saves, sgb_saves) =
            if let Some(sgb_id) = system.snes_sgb_boot_identity() {
                let sgb_saves = system
                    .snes_sgb_cart()
                    .filter(|cart| battery_backed && cart.config().battery)
                    .map(|cart| {
                        let key = SnesSaveKey {
                            normalized_prg_sha256: sgb_id.gb_rom_sha256,
                            sram_bytes: cart.config().ram_bytes,
                            mapper_family: system.snes_mapper().identity(),
                        };
                        saves::SgbSaves::new(key)
                    });
                let digest = saves::initial_sgb_digest(&system, battery_backed);
                (digest, None, sgb_saves)
            } else {
                let ram = system.snes_sram();
                let digest: [u8; 32] = Sha256::digest(ram).into();
                let saves = (battery_backed && !ram.is_empty()).then(|| {
                    let key = SnesSaveKey {
                        normalized_prg_sha256: system.snes_media_digest(),
                        sram_bytes: ram.len(),
                        mapper_family: system.snes_mapper().identity(),
                    };
                    saves::SnesSaves::new(key, ram)
                });
                (digest, saves, None)
            };
        let xband_saves = system
            .snes_xband_boot_identity()
            .zip(system.snes_xband_sram())
            .map(|(id, bytes)| {
                let key = SnesSaveKey {
                    normalized_prg_sha256: id.rom_sha256,
                    sram_bytes: bytes.len(),
                    mapper_family: 0x7c | id.profile.identity(),
                };
                saves::SnesSaves::new(key, bytes)
            });
        let identity = build_identity(&system, initial_sram_sha256, false, false);
        let confirmed_rtc = system.snes_rtc_persistence();
        let (option_categories, option_defs) = snes_option_schema();
        let mut devices: Vec<_> = port_devices().collect();
        if system.snes_has_xband() {
            devices.push(PortDevice {
                id: SNES_XBAND_KEYBOARD,
                label: "XBAND keyboard".into(),
            });
        }
        let states = Box::new(state::States::new(&system));
        Self {
            debug: SnesDebugSession::for_play(system),
            states,
            stage: SnesAvStage::new(),
            picture: Picture::new(),
            prediction: None,
            run_ahead: None,
            pcm_scratch: Vec::with_capacity(1024),
            digests: None,
            last_audio_complete: false,
            next_index: 0,
            saves,
            sgb_saves,
            xband_saves,
            confirmed_rtc,
            pending_rtc: None,
            initial_sram_sha256,
            identity,
            movie: None,
            claim: None,
            cold_boot_invalidated: false,
            outside_writes: 0,
            debugger_writes: 0,
            cheats_active: false,
            cheats: top_cheats::Patches::new(),
            machine_altering_options: Vec::new(),
            option_categories,
            option_defs,
            info: CoreInfo {
                name: "TopEmu · Super Nintendo".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Super Nintendo".into(), "Super Famicom".into()],
                content_types: vec!["cartridge".into()],
            },
            caps: SessionCaps {
                probe: true,
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            port_devices: devices,
            profiling: None,
            #[cfg(test)]
            test_claim_ipl_override: None,
        }
    }

    pub fn set_profiling(&mut self, hooks: Option<top_core::profile::Callbacks>) {
        self.profiling = hooks;
    }

    #[must_use]
    pub const fn system(&self) -> &System<Snes> {
        &self.debug.system
    }

    pub fn system_mut(&mut self) -> &mut System<Snes> {
        &mut self.debug.system
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.debug.system.cut()
    }

    #[must_use]
    pub fn board(&self) -> Board {
        self.debug.system.snes_board()
    }

    #[must_use]
    pub fn mapper(&self) -> Mapper {
        self.debug.system.snes_mapper()
    }

    #[must_use]
    pub fn multitap_enabled(&self) -> bool {
        self.debug.system.snes_multitap_enabled()
    }

    #[must_use]
    pub fn has_xband(&self) -> bool {
        self.debug.system.snes_has_xband()
    }

    #[must_use]
    pub fn has_sgb(&self) -> bool {
        self.debug.system.snes_sgb_boot_identity().is_some()
    }

    #[must_use]
    pub fn set_xband_keyboard(&mut self, attached: bool) -> bool {
        self.debug.system.snes_set_xband_keyboard(attached)
    }

    #[must_use]
    pub fn xband_keyboard_attached(&self) -> bool {
        self.debug.system.snes_xband_keyboard_attached()
    }

    #[must_use]
    pub fn xband_keyboard_push_scancode(&mut self, byte: u8) -> bool {
        self.debug.system.snes_xband_keyboard_push_scancode(byte)
    }

    #[must_use]
    pub fn xband_keyboard_push_make(&mut self, code: u8, extended: bool) -> bool {
        self.debug
            .system
            .snes_xband_keyboard_push_make(code, extended)
    }

    #[must_use]
    pub fn xband_keyboard_push_break(&mut self, code: u8, extended: bool) -> bool {
        self.debug
            .system
            .snes_xband_keyboard_push_break(code, extended)
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        if self.debug.system.snes_board().pal() {
            PAL_TICKS_PER_SECOND
        } else {
            NTSC_TICKS_PER_SECOND
        }
    }

    /// Exact rational master-clock frequency in Hz (`236,250,000 / 11` NTSC or
    /// `21,281,370 / 1` PAL).
    #[must_use]
    pub fn ticks_per_second_ratio(&self) -> Ratio {
        if self.debug.system.snes_board().pal() {
            ratio(21_281_370, 1)
        } else {
            ratio(236_250_000, 11)
        }
    }

    /// Canonical `VID2` and `AUD1` digests of the last completed field.
    /// `None` after an incomplete mid-field external `File` restore.
    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// Whether the last published field had complete canonical audio.
    #[must_use]
    pub const fn last_audio_complete(&self) -> bool {
        self.last_audio_complete
    }

    #[must_use]
    pub const fn last_field_info(&self) -> Option<FieldInfo> {
        self.picture.info
    }

    #[must_use]
    pub const fn last_presentation(&self) -> Option<SnesPresentationInfo> {
        self.picture.pres
    }

    /// Map the rendered picture to the light guns' low-resolution beam grid.
    #[must_use]
    pub fn gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let frame = self.retained_picture()?;
        let visible_lines = self.picture.pres?.visible_lines;
        Some(top_host_api::GunGeometry {
            source: [frame.width, frame.height],
            active: [0, 0, frame.width, frame.height],
            beam: [256, visible_lines],
        })
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    #[must_use]
    pub const fn replay_identity(&self) -> &SnesReplayIdentity {
        &self.identity
    }

    /// Resolved normalized PRG SHA-256 used for `Hardcore` achievement lookup
    /// (never the raw copier-prefixed file digest).
    #[must_use]
    pub fn hardcore_lookup_digest(&self) -> [u8; 32] {
        self.debug.system.snes_media_digest()
    }

    /// Resolved normalized PRG bytes used for `Hardcore` achievement hashing.
    #[must_use]
    pub fn hardcore_lookup_rom(&self) -> &[u8] {
        self.debug.system.snes_memory(Memory::Rom)
    }

    /// Snapshot the current `#882` [`SnesAvPrefix`] for internal stop/replay.
    #[must_use]
    pub fn snapshot_av_prefix(&self) -> Option<SnesAvPrefix> {
        self.stage.snapshot_prefix()
    }

    /// Restore a previously captured internal [`SnesAvPrefix`].
    pub fn restore_av_prefix(&mut self, prefix: SnesAvPrefix) {
        self.stage.restore_prefix(prefix);
    }

    /// Active field descriptor currently open in [`SnesAvStage`], if any.
    #[must_use]
    pub const fn active_field(&self) -> Option<SnesField> {
        self.stage.active_field()
    }

    /// Advance the machine to an arbitrary mid-field cut through [`SnesAvStage`],
    /// preserving `#882` prefix staging. Intended for exact continuation fixtures
    /// and debugger/stop workflows. Rules and logs do not see this run.
    #[must_use]
    pub fn run_to_cut(&mut self, target: Time) -> StopOutcome {
        self.stage.run_to(
            &mut self.debug.system,
            target,
            DebugRequest::default(),
            &mut (),
        )
    }

    /// Build a [`SnesPeerIdentity`] for netplay handshake compatibility checks.
    #[must_use]
    pub fn peer_identity(&self, ranked: bool) -> SnesPeerIdentity {
        let board = self.debug.system.snes_board();
        let ipl = self.effective_ipl();
        SnesPeerIdentity {
            machine_fingerprint: self.identity.machine_fingerprint,
            behaviour_epoch: self.identity.behaviour_epoch,
            schema_digest: self.identity.schema_digest,
            board,
            pal: board.pal(),
            warm_apu: matches!(board, Board::Ntsc3Chip21332040 | Board::Pal3Chip21332040),
            mapper: self.debug.system.snes_mapper(),
            ipl,
            firmware: SnesFirmwareClass::from_ipl(ipl),
            normalized_media_sha256: self.debug.system.snes_media_digest(),
            initial_sram_sha256: self.initial_sram_sha256,
            multitap_port2: self.debug.system.snes_multitap_enabled(),
            peripherals: self.identity.peripherals,
            ranked,
            machine_altering_active: self.machine_altering_active(),
        }
    }

    /// Current run-ahead depth (`None` when disabled or under an integrity claim).
    #[must_use]
    pub const fn run_ahead_depth(&self) -> Option<NonZeroU8> {
        self.run_ahead
    }

    /// Configure run-ahead depth (`None` disables). Ignored while a claim is active.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) {
        let depth = depth.filter(|_| self.claim.is_none());
        self.run_ahead = depth;
        if depth.is_none() {
            self.prediction = None;
        }
    }

    /// Active ADR-0005 integrity claim, if any.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.claim
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.claim.is_some()
    }

    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.outside_writes
            .wrapping_add(self.debug.outside_writes())
    }

    #[must_use]
    pub fn machine_altering_active(&self) -> bool {
        self.cheats_active || !self.machine_altering_options.is_empty()
    }

    /// Toggle integrity mode (`true` enters `Hardcore`, `false` leaves the claim).
    ///
    /// # Errors
    /// Same admission refusals as [`Self::enter_integrity_claim`].
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.claim.is_some() {
                return Ok(());
            }
            self.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    /// Admit an ADR-0005 integrity claim (`Verify`, `Hardcore`, or `Ranked`).
    ///
    /// Explicitly refuses `OpenIpl`, any active cheat, any machine-altering
    /// option, and any timeline not at a clean cold boot (`cut == 0`).
    ///
    /// # Errors
    /// Returns [`DebugError::IntegrityOption`] or [`DebugError::IntegrityRequiresColdBoot`].
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if matches!(self.effective_ipl(), IplIdentity::OpenIpl(_)) {
            return Err(DebugError::IntegrityOption(CLAIM_OPEN_IPL));
        }
        if !self.machine_altering_options.is_empty() {
            return Err(DebugError::IntegrityOption(CLAIM_MACHINE_ALTERING));
        }
        if self.cheats_active || !self.cheats.is_empty() {
            return Err(DebugError::IntegrityOption(CLAIM_CHEATS));
        }
        if self.cold_boot_invalidated
            || self.outside_writes() != 0
            || self.cut() != Time::snes_master(0)
        {
            return Err(DebugError::IntegrityRequiresColdBoot);
        }
        self.claim = Some(claim);
        self.debug.disarm();
        self.run_ahead = None;
        self.prediction = None;
        self.states.rewind = None;
        self.movie = None;
        Ok(())
    }

    /// End the active integrity claim. Re-entering requires a fresh cold boot.
    pub fn leave_integrity_claim(&mut self) {
        if self.claim.take().is_some() {
            self.cold_boot_invalidated = true;
        }
    }

    /// Validate a decoded SNES cheat against this resolved board's actual
    /// writable storage and cartridge ROM mapping.
    ///
    /// - Game Genie (`Patch::RomByte`): valid against 24-bit logical cartridge
    ///   ROM addresses (excluding WRAM and system-bank I/O).
    /// - PAR / RAM (`Patch::RamByte`, `Patch::RamWord`): valid ONLY on the
    ///   declared writable subset (WRAM `$7E:0000..=$7F:FFFF` and its low-bank
    ///   mirrors `$00..=$3F/$80..=$BF:$0000..=$1FFF`, plus cartridge SRAM when
    ///   the resolved board actually has SRAM mapped at that address). All
    ///   other targets (ROM, PPU/CPU I/O ports, unmapped space, or SRAM when
    ///   absent) are explicitly rejected.
    ///
    /// # Errors
    /// Returns [`SnesCheatError`] explaining why the target is unsupported.
    pub fn validate_cheat(&self, patch: top_cheats::Patch) -> Result<(), SnesCheatError> {
        let map = self.debug.system.snes_address_map();
        let sram_len = self.debug.system.snes_sram().len();
        match patch {
            top_cheats::Patch::RomByte { address, .. } => {
                top_cheats::validate(top_cheats::System::Snes, patch)
                    .map_err(SnesCheatError::Decode)?;
                match map.logical_target(address) {
                    Some(SnesLogicalTarget::Rom(_)) => Ok(()),
                    Some(SnesLogicalTarget::Wram(_)) => Err(SnesCheatError::UnsupportedTarget {
                        address,
                        reason: "Game Genie patches cartridge ROM reads, not WRAM",
                    }),
                    Some(SnesLogicalTarget::Sram(_)) => Err(SnesCheatError::UnsupportedTarget {
                        address,
                        reason: "Game Genie patches cartridge ROM reads, not SRAM",
                    }),
                    Some(SnesLogicalTarget::DevicePort) => Err(SnesCheatError::UnsupportedTarget {
                        address,
                        reason: "Game Genie cannot patch console I/O ports",
                    }),
                    Some(SnesLogicalTarget::Unmapped) | None => {
                        Err(SnesCheatError::UnsupportedTarget {
                            address,
                            reason: "address is not mapped to cartridge ROM on this board",
                        })
                    }
                }
            }
            top_cheats::Patch::RamByte { address, .. } => {
                validate_writable_byte(map, sram_len, address).map(|_| ())
            }
            top_cheats::Patch::RamWord { address, .. } => {
                let next = address
                    .checked_add(1)
                    .ok_or(SnesCheatError::UnsupportedTarget {
                        address,
                        reason: "word write overflows 24-bit address space",
                    })?;
                let first = validate_writable_byte(map, sram_len, address)?;
                let second = validate_writable_byte(map, sram_len, next)?;
                if first.0 != second.0 || second.1 != first.1 + 1 {
                    return Err(SnesCheatError::UnsupportedTarget {
                        address,
                        reason: "word write crosses a writable memory boundary",
                    });
                }
                Ok(())
            }
            top_cheats::Patch::RomWord { address, .. } => Err(SnesCheatError::UnsupportedTarget {
                address,
                reason: "SNES Game Genie uses byte-wide patches",
            }),
        }
    }

    /// Validate and install SNES cheats, routing any non-empty installation
    /// through the integrity gate and replay identity.
    ///
    /// # Errors
    /// Refuses active integrity claims or any patch targeting unsupported
    /// memory before modifying active cheats.
    pub fn set_cheats_checked(
        &mut self,
        patches: top_cheats::Patches,
    ) -> Result<top_cheats::Support, SnesCheatError> {
        if self.claim.is_some() {
            return Err(SnesCheatError::RefusedByClaim);
        }
        for &(address, value, compare) in patches.rom_bytes() {
            self.validate_cheat(top_cheats::Patch::RomByte {
                address,
                value,
                compare,
            })?;
        }
        for &patch in patches.ram_writes() {
            self.validate_cheat(patch)?;
        }
        if !patches.is_empty() {
            self.record_outside_write();
            self.movie = None;
        }
        self.debug.system.snes_set_cheats(patches.clone());
        self.cheats_active = !patches.is_empty();
        self.cheats = patches;
        self.refresh_identity();
        Ok(top_cheats::Support::FULL)
    }

    /// Infallible runtime cheat setter (filters unsupported targets against
    /// this resolved board; returns `Support::NONE` while a claim is active).
    #[allow(clippy::needless_pass_by_value)]
    pub fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.claim.is_some() {
            return top_cheats::Support::NONE;
        }
        let mut accepted = Vec::new();
        for &(address, value, compare) in patches.rom_bytes() {
            let patch = top_cheats::Patch::RomByte {
                address,
                value,
                compare,
            };
            if self.validate_cheat(patch).is_ok() {
                accepted.push(patch);
            }
        }
        for &patch in patches.ram_writes() {
            if self.validate_cheat(patch).is_ok() {
                accepted.push(patch);
            }
        }
        let filtered = top_cheats::Patches::from_patches(accepted);
        if !filtered.is_empty() {
            self.record_outside_write();
            self.movie = None;
        }
        self.debug.system.snes_set_cheats(filtered.clone());
        self.cheats_active = !filtered.is_empty();
        self.cheats = filtered;
        self.refresh_identity();
        top_cheats::Support::FULL
    }

    #[must_use]
    pub fn cheats(&self) -> &top_cheats::Patches {
        &self.cheats
    }

    fn collect_par_writes(&self) -> Vec<SnesMemoryWrite> {
        let map = self.debug.system.snes_address_map();
        let sram_len = self.debug.system.snes_sram().len();
        let mut writes = Vec::new();
        for patch in self.cheats.ram_writes() {
            match *patch {
                top_cheats::Patch::RamByte { address, value } => {
                    if let Ok((region, offset)) = validate_writable_byte(map, sram_len, address) {
                        writes.push(SnesMemoryWrite {
                            region,
                            offset,
                            bytes: vec![value],
                        });
                    }
                }
                top_cheats::Patch::RamWord { address, value } => {
                    if let Some(next) = address.checked_add(1)
                        && let Ok((r0, o0)) = validate_writable_byte(map, sram_len, address)
                        && let Ok((r1, o1)) = validate_writable_byte(map, sram_len, next)
                        && r0 == r1
                        && o1 == o0 + 1
                    {
                        writes.push(SnesMemoryWrite {
                            region: r0,
                            offset: o0,
                            bytes: value.to_le_bytes().to_vec(),
                        });
                    }
                }
                top_cheats::Patch::RomByte { .. } | top_cheats::Patch::RomWord { .. } => {}
            }
        }
        writes
    }

    /// Apply this field's validated PAR/RAM writes through `snes_debug_write_memory`.
    /// Returns `true` when at least one guest RAM byte changed.
    pub fn apply_par_cheats_field(&mut self) -> bool {
        if self.claim.is_some() || self.cheats.ram_is_empty() {
            return false;
        }
        let writes = self.collect_par_writes();
        if writes.is_empty() {
            return false;
        }
        match self.debug.system.snes_debug_write_memory(&writes) {
            Ok(changes) if !changes.is_empty() => {
                self.record_outside_write();
                true
            }
            _ => false,
        }
    }

    /// Submit a timestamped SNES input event.
    ///
    /// # Errors
    /// Refuses live input under `Verify`, past/foreign timestamps, or invalid ports.
    pub fn submit_input(&mut self, at: Time, event: SnesInputEvent) -> Result<(), EventError> {
        if self.claim == Some(IntegrityClaim::Verify) {
            return Err(EventError::Refused);
        }
        self.apply_recorded_input(at, event)
    }

    pub(super) fn apply_recorded_input(
        &mut self,
        at: Time,
        event: SnesInputEvent,
    ) -> Result<(), EventError> {
        let grid = self.debug.system.snes_board().clocks();
        let cut = self.cut();
        if !grid
            .compare(cut, at)
            .is_some_and(core::cmp::Ordering::is_le)
        {
            return Err(EventError::Past);
        }
        match event {
            SnesInputEvent::Pad { port, buttons } => {
                if !self.debug.system.snes_pad(usize::from(port), buttons) {
                    return Err(EventError::Unsupported);
                }
            }
            SnesInputEvent::Port2Multitap { enabled } => {
                self.debug.system.snes_set_multitap(enabled);
                self.refresh_identity();
            }
            SnesInputEvent::MultitapPad { subport, buttons } => {
                if !self
                    .debug
                    .system
                    .snes_multitap_pad(usize::from(subport), buttons)
                {
                    return Err(EventError::Unsupported);
                }
            }
            SnesInputEvent::Peripheral { port, kind } => {
                if !self
                    .debug
                    .system
                    .snes_set_peripheral(usize::from(port), kind)
                {
                    return Err(EventError::Unsupported);
                }
                self.refresh_identity();
            }
            SnesInputEvent::Mouse { port, input } => {
                if !self.debug.system.snes_mouse(usize::from(port), input) {
                    return Err(EventError::Unsupported);
                }
            }
            SnesInputEvent::Gun { secondary, input } => {
                if !self.debug.system.snes_gun(secondary, input) {
                    return Err(EventError::Unsupported);
                }
            }
            SnesInputEvent::Reset => {
                let reset_edge = if at.domain == top_host_api::DomainId::SnesMaster {
                    at
                } else {
                    let (master, _) = grid.frontiers(at).ok_or(EventError::Unsupported)?;
                    Time::snes_master(master)
                };
                if !self.debug.system.snes_reset_at(reset_edge) {
                    return Err(EventError::Full);
                }
            }
        }
        self.cold_boot_invalidated = true;
        if let Some(movie) = &mut self.movie {
            movie.entries.push(SnesMovieEntry { cut, at, event });
        }
        Ok(())
    }

    pub(super) fn idle_netplay_input(&self) -> SnesNetplayInput {
        let [kind1, kind2] = self.identity.peripherals;
        let port1 = if kind1 == SnesPeripheral::Mouse {
            SnesPort1Input::Mouse(SnesMouseInput::default())
        } else {
            SnesPort1Input::Standard(Some(0))
        };
        let port2 = match kind2 {
            SnesPeripheral::Pad => SnesPort2Input::Standard(Some(0)),
            SnesPeripheral::Multitap => SnesPort2Input::Multitap([Some(0); 4]),
            SnesPeripheral::Mouse => SnesPort2Input::Mouse(SnesMouseInput::default()),
            SnesPeripheral::SuperScope => SnesPort2Input::SuperScope(SnesGunInput::default()),
            SnesPeripheral::Justifier => SnesPort2Input::Justifier(SnesGunInput::default()),
            SnesPeripheral::DualJustifier => {
                SnesPort2Input::DualJustifier([SnesGunInput::default(); 2])
            }
        };
        SnesNetplayInput {
            port1,
            port2,
            warm_reset: false,
        }
    }

    pub(super) fn apply_netplay_input(&mut self, input: SnesNetplayInput) {
        let kind1 = match input.port1 {
            SnesPort1Input::Standard(_) => SnesPeripheral::Pad,
            SnesPort1Input::Mouse(_) => SnesPeripheral::Mouse,
        };
        let kind2 = match input.port2 {
            SnesPort2Input::Standard(_) => SnesPeripheral::Pad,
            SnesPort2Input::Multitap(_) => SnesPeripheral::Multitap,
            SnesPort2Input::Mouse(_) => SnesPeripheral::Mouse,
            SnesPort2Input::SuperScope(_) => SnesPeripheral::SuperScope,
            SnesPort2Input::Justifier(_) => SnesPeripheral::Justifier,
            SnesPort2Input::DualJustifier(_) => SnesPeripheral::DualJustifier,
        };
        if self.identity.peripherals != [kind1, kind2] {
            let _ = self.debug.system.snes_set_peripheral(0, kind1);
            let _ = self.debug.system.snes_set_peripheral(1, kind2);
            self.refresh_identity();
        }
        match input.port1 {
            SnesPort1Input::Standard(pad) => {
                let _ = self.debug.system.snes_pad(0, pad);
            }
            SnesPort1Input::Mouse(mouse) => {
                let _ = self.debug.system.snes_mouse(0, mouse);
            }
        }
        match input.port2 {
            SnesPort2Input::Standard(pad) => {
                let _ = self.debug.system.snes_pad(1, pad);
            }
            SnesPort2Input::Multitap(subports) => {
                for (idx, pad) in subports.into_iter().enumerate() {
                    let _ = self.debug.system.snes_multitap_pad(idx, pad);
                }
            }
            SnesPort2Input::Mouse(mouse) => {
                let _ = self.debug.system.snes_mouse(1, mouse);
            }
            SnesPort2Input::SuperScope(gun) | SnesPort2Input::Justifier(gun) => {
                let _ = self.debug.system.snes_gun(false, gun);
            }
            SnesPort2Input::DualJustifier([blue, pink]) => {
                let _ = self.debug.system.snes_gun(false, blue);
                let _ = self.debug.system.snes_gun(true, pink);
            }
        }
        if input.warm_reset {
            let cut = self.cut();
            let master = self
                .debug
                .system
                .snes_board()
                .clocks()
                .frontiers(cut)
                .map_or(cut.edge, |(m, _)| m);
            let _ = self.debug.system.snes_reset_at(Time::snes_master(master));
        }
    }

    /// Start recording accepted inputs from the current cut.
    ///
    /// # Errors
    /// Refused while a claim is active or if the starting File checkpoint fails.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        self.note_debugger_writes();
        let mut checkpoint = Buffer(Vec::new());
        let _ = self.save_state(StateContext::File, &mut checkpoint)?;
        self.movie = Some(SnesMovie {
            identity: self.identity.clone(),
            checkpoint: checkpoint.0,
            entries: Vec::new(),
        });
        Ok(())
    }

    /// Finish recording and return the completed [`SnesMovie`].
    pub fn finish_movie(&mut self) -> Option<SnesMovie> {
        self.note_debugger_writes();
        self.movie.take()
    }

    /// Account for the writes a debugger made since the last call. A recording
    /// holds input only, so it cannot span one.
    fn note_debugger_writes(&mut self) {
        let writes = self.debug.outside_writes();
        if writes != self.debugger_writes {
            self.debugger_writes = writes;
            self.cold_boot_invalidated = true;
            self.movie = None;
        }
    }

    pub(super) fn record_outside_write(&mut self) {
        self.outside_writes = self.outside_writes.wrapping_add(1);
        self.cold_boot_invalidated = true;
    }

    pub(super) fn record_load_report(&mut self, report: LoadReport) {
        self.cold_boot_invalidated = true;
        if report.compatibility == top_state::file::Compatibility::Migrated || report.tainted {
            self.outside_writes = self.outside_writes.wrapping_add(1);
        }
    }

    pub(super) fn restored_external_file_timeline(&mut self) {
        self.debug.note_timeline_changed();
        self.digests = None;
        self.last_audio_complete = false;
        self.picture.clear();
        self.prediction = None;
        self.movie = None;
        let _ = self.stage.on_external_file_restore(&self.debug.system);
        self.refresh_identity();
    }

    pub(super) fn restored_internal_timeline(&mut self) {
        self.debug.note_timeline_changed();
        self.digests = None;
        self.last_audio_complete = false;
        self.picture.clear();
        self.prediction = None;
        self.movie = None;
        self.stage.discard_prefix();
        self.refresh_identity();
    }

    fn refresh_identity(&mut self) {
        self.identity = build_identity(
            &self.debug.system,
            self.initial_sram_sha256,
            self.cheats_active,
            self.machine_altering_active(),
        );
    }

    fn effective_ipl(&self) -> IplIdentity {
        #[cfg(test)]
        if let Some(override_ipl) = self.test_claim_ipl_override {
            return override_ipl;
        }
        self.debug.system.snes_ipl_identity()
    }

    // Coordinates field-entry writes, the optional monitor, the debugger's run and publication.
    #[allow(clippy::too_many_lines)]
    fn advance_field(
        &mut self,
        ctl: RunControl,
        audio_sink: &mut dyn top_host_api::AudioSink,
    ) -> RunOutcome {
        let retained = ctl.phase == ExecutionPhase::Retained;
        // Cheats and freezes write where a field opens (including speculative
        // run-ahead), never where a debugger stop left one half done.
        if self
            .stage
            .active_field()
            .is_none_or(|field| field.start == self.cut())
        {
            if ctl.phase == ExecutionPhase::Speculative {
                self.apply_par_cheats_speculative();
            } else {
                let _ = self.apply_par_cheats_field();
            }
            self.debug.freeze_field(retained);
            self.pcm_scratch.clear();
        }
        self.note_debugger_writes();

        let target = match self.stage.active_field() {
            Some(field) => field.target,
            None => self.stage.begin_field(&self.debug.system).target,
        };
        let monitor = ctl.audio && retained && self.debug.audio_tools.mix.audible() != u8::MAX;
        let stop = match self.debug.run_field(
            &mut self.stage,
            target,
            monitor.then_some(&mut self.pcm_scratch),
            self.profiling,
            retained,
        ) {
            Ok(Some(stop)) if !stop.field_finalized => return RunOutcome::Stopped(stop),
            Ok(stop) => stop,
            Err(cut) => return RunOutcome::Stopped(stopped(cut, target)),
        };

        let Some(published) = self.stage.finish(&self.debug.system) else {
            return RunOutcome::Stopped(stopped(self.cut(), target));
        };
        let host_info = FieldInfo {
            index: published.video.info.index,
            start: Time::snes_master(published.video.info.start),
            end: Time::snes_master(published.video.info.end),
            parity: published.video.info.parity,
            aligned: published.video.info.aligned,
            start_cut: published.video.info.start_cut,
            complete: published.video.info.complete,
            standard: published.video.info.standard,
            aperture: published.video.info.aperture,
        };
        self.next_index = self.next_index.wrapping_add(1);
        self.last_audio_complete = published.audio_complete;
        self.digests = published
            .video_digest
            .zip(published.audio_digest)
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });

        if ctl.audio && !published.audio.is_empty() {
            let first = published.audio[0].index;
            if !monitor || self.pcm_scratch.len() != published.audio.len() {
                self.pcm_scratch.clear();
                self.pcm_scratch
                    .extend(published.audio.iter().map(|sample| sample.stereo));
            }
            audio_sink.push(PcmBatch {
                first,
                rate: PCM_RATE,
                frames: &self.pcm_scratch,
            });
        }
        if ctl.video {
            self.picture.render(
                &published.video,
                published.overscan,
                host_info,
                self.debug.ppu_layer_mask,
                &self.debug.system,
            );
        }

        if retained && self.digests.is_some() {
            self.confirm_retained_sram();
            self.confirmed_rtc = self.debug.system.snes_rtc_persistence();
        }
        stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }

    fn apply_par_cheats_speculative(&mut self) {
        if self.claim.is_some() || self.cheats.ram_is_empty() {
            return;
        }
        let writes = self.collect_par_writes();
        if !writes.is_empty() {
            let _ = self.debug.system.snes_debug_write_memory(&writes);
        }
    }

    /// Run `depth` speculative fields ahead in a private slot and stage the
    /// predicted picture without altering retained state, audio, or SRAM.
    fn predict(&mut self, depth: NonZeroU8) -> bool {
        let mut pred = self.prediction.take().unwrap_or_else(|| {
            Box::new(Prediction {
                slot: self.debug.system.slot(),
                stage: SnesAvStage::new(),
                picture: Picture::new(),
            })
        });
        if self.debug.system.save(&mut pred.slot).is_err() {
            self.prediction = Some(pred);
            return false;
        }
        let mut ok = true;
        for step in 0..depth.get() {
            self.apply_par_cheats_speculative();
            self.debug.freeze_field(false);
            let _ = pred.stage.begin_field(&self.debug.system);
            let outcome =
                pred.stage
                    .run_field(&mut self.debug.system, DebugRequest::default(), &mut ());
            if !matches!(outcome, StopOutcome::Reached(_)) {
                ok = false;
                break;
            }
            if let Some(published) = pred.stage.finish(&self.debug.system) {
                if step + 1 == depth.get() {
                    let host_info = FieldInfo {
                        index: published.video.info.index,
                        start: Time::snes_master(published.video.info.start),
                        end: Time::snes_master(published.video.info.end),
                        parity: published.video.info.parity,
                        aligned: published.video.info.aligned,
                        start_cut: published.video.info.start_cut,
                        complete: published.video.info.complete,
                        standard: published.video.info.standard,
                        aperture: published.video.info.aperture,
                    };
                    pred.picture.render(
                        &published.video,
                        published.overscan,
                        host_info,
                        self.debug.ppu_layer_mask,
                        &self.debug.system,
                    );
                }
            } else {
                ok = false;
                break;
            }
        }
        self.debug
            .system
            .load(&mut pred.slot)
            .expect("restore SNES run-ahead private slot");
        pred.stage.discard_prefix();
        self.prediction = Some(pred);
        ok
    }
}

fn validate_writable_byte(
    map: top_core::snes::SnesAddressMap,
    sram_len: usize,
    address: u32,
) -> Result<(Memory, usize), SnesCheatError> {
    match map.logical_target(address) {
        Some(SnesLogicalTarget::Wram(offset)) => Ok((Memory::Wram, offset)),
        Some(SnesLogicalTarget::Sram(offset)) => {
            if sram_len == 0 {
                Err(SnesCheatError::NoSram)
            } else {
                Ok((Memory::Sram, offset))
            }
        }
        Some(SnesLogicalTarget::Rom(_)) => {
            if sram_len == 0 && top_cheats::snes_is_candidate_sram(address) {
                Err(SnesCheatError::NoSram)
            } else {
                Err(SnesCheatError::UnsupportedTarget {
                    address,
                    reason: "PAR writes target writable WRAM/SRAM, not cartridge ROM",
                })
            }
        }
        Some(SnesLogicalTarget::DevicePort) => Err(SnesCheatError::UnsupportedTarget {
            address,
            reason: "PAR writes to console PPU/CPU/APU I/O registers are unsupported",
        }),
        Some(SnesLogicalTarget::Unmapped) => {
            if sram_len == 0 && top_cheats::snes_is_candidate_sram(address) {
                Err(SnesCheatError::NoSram)
            } else {
                Err(SnesCheatError::UnsupportedTarget {
                    address,
                    reason: "address is unmapped on this SNES board",
                })
            }
        }
        None => Err(SnesCheatError::UnsupportedTarget {
            address,
            reason: "address exceeds 24-bit SNES bus range",
        }),
    }
}

fn build_identity(
    system: &System<Snes>,
    initial_sram_sha256: [u8; 32],
    cheats_active: bool,
    machine_altering_active: bool,
) -> SnesReplayIdentity {
    let (machine_fingerprint, behaviour_epoch, schema_digest) = system.snes_state_identity();
    let ipl = system.snes_ipl_identity();
    let power = system.snes_power_on();
    SnesReplayIdentity {
        machine_fingerprint,
        behaviour_epoch,
        schema_digest,
        board: system.snes_board(),
        mapper: system.snes_mapper(),
        ipl,
        firmware: SnesFirmwareClass::from_ipl(ipl),
        power_seed: power.seed,
        power_profile: match power.profile {
            FillProfile::Seeded => 0,
            FillProfile::Zeros => 1,
            FillProfile::Ones => 2,
        },
        normalized_media_sha256: system.snes_media_digest(),
        initial_sram_sha256,
        rtc_boot: system.snes_rtc_boot_policy(),
        multitap_port2: system.snes_multitap_enabled(),
        peripherals: [0, 1].map(|port| system.snes_peripheral(port).unwrap_or_default()),
        cheats_active,
        machine_altering_active,
    }
}

/// Convert libretro joypad button bitmask into SNES 16-bit serial order
/// (MSB-first `B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R, 0000`)
/// suppressing simultaneous opposite D-pad contacts (`sys.rs` §5).
#[must_use]
pub const fn snes_pad_from_host_buttons(mut buttons: u16) -> u16 {
    if (buttons & 0x0030) == 0x0030 {
        buttons &= !0x0030;
    }
    if (buttons & 0x00C0) == 0x00C0 {
        buttons &= !0x00C0;
    }
    (buttons & 0x0FFF).reverse_bits()
}

impl SnesSession {
    fn attach_xband_keyboard(&mut self) -> Result<(), EventError> {
        if !self.debug.system.snes_has_xband() {
            return Err(EventError::Unsupported);
        }
        if self.claim == Some(IntegrityClaim::Verify) {
            return Err(EventError::Refused);
        }
        let _ = self.debug.system.snes_set_xband_keyboard(true);
        self.refresh_identity();
        self.cold_boot_invalidated = true;
        Ok(())
    }

    fn push_xband_key(&mut self, scan: [u8; 8]) -> Result<(), EventError> {
        if !self.debug.system.snes_xband_keyboard_attached() {
            return Err(EventError::Unsupported);
        }
        if self.claim == Some(IntegrityClaim::Verify) {
            return Err(EventError::Refused);
        }
        let len = scan.iter().position(|&b| b == 0).unwrap_or(scan.len());
        if self.debug.system.snes_xband_keyboard_queued() + len > XBAND_KEYBOARD_QUEUE_CAP {
            return Err(EventError::Full);
        }
        for &byte in &scan[..len] {
            let _ = self.debug.system.snes_xband_keyboard_push_scancode(byte);
        }
        self.cold_boot_invalidated = true;
        Ok(())
    }
}

impl CoreSession for SnesSession {
    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &self.caps
    }

    fn av_info(&self) -> AvInfo {
        let fps = if self.debug.system.snes_board().pal() {
            PAL_FPS
        } else {
            NTSC_FPS
        };
        AvInfo {
            width: self.picture.width,
            height: self.picture.height,
            max_width: MAX_WIDTH,
            max_height: MAX_HEIGHT,
            aspect: ASPECT_4_3,
            fps,
            sample_rate: PCM_RATE,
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
        let at = ev.at.unwrap_or_else(|| self.cut());
        match ev.kind {
            HostEventKind::Pad { port, buttons } if port <= 1 => {
                let port = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
                let serial = snes_pad_from_host_buttons(buttons);
                self.submit_input(
                    at,
                    SnesInputEvent::Pad {
                        port,
                        buttons: Some(serial),
                    },
                )
            }
            HostEventKind::TapPad {
                ea: false,
                port: 1,
                socket,
                buttons,
            } if socket < 4 => {
                let serial = snes_pad_from_host_buttons(buttons);
                self.submit_input(
                    at,
                    SnesInputEvent::MultitapPad {
                        subport: socket,
                        buttons: Some(serial),
                    },
                )
            }
            HostEventKind::Reset(ResetKind::Soft) => self.submit_input(at, SnesInputEvent::Reset),
            HostEventKind::Option { key, value }
                if key == SNES_RUN_AHEAD_KEY || (self.has_sgb() && key == "gb.run_ahead") =>
            {
                if self.claim.is_some() {
                    return Err(EventError::Refused);
                }
                let depth = match value.as_str() {
                    "0" => None,
                    "1" => NonZeroU8::new(1),
                    "2" => NonZeroU8::new(2),
                    _ => return Err(EventError::Unsupported),
                };
                self.set_run_ahead(depth);
                Ok(())
            }
            HostEventKind::Option { key, value }
                if key == SNES_PORT2_KEY && value == "xband-keyboard" =>
            {
                self.attach_xband_keyboard()
            }
            HostEventKind::Option { key, value } if SNES_PORT_KEYS.contains(&key.as_str()) => {
                let port = u8::from(key == SNES_PORT2_KEY);
                let kind = snes_peripheral_from_option(usize::from(port), &value)
                    .ok_or(EventError::Unsupported)?;
                self.submit_input(at, SnesInputEvent::Peripheral { port, kind })
            }
            HostEventKind::XbandKey { port: 1, scan } => self.push_xband_key(scan),
            HostEventKind::Mouse {
                port,
                dx,
                dy,
                buttons,
            } if port <= 1 => {
                let port = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
                let input = SnesMouseInput {
                    dx,
                    dy: dy.saturating_neg(),
                    buttons: buttons & 3,
                };
                self.submit_input(at, SnesInputEvent::Mouse { port, input })
            }
            HostEventKind::Gun {
                port: 1,
                secondary,
                input,
            } => {
                let input = SnesGunInput {
                    aim: (!input.offscreen).then_some([input.x, input.y]),
                    buttons: input.buttons,
                };
                self.submit_input(at, SnesInputEvent::Gun { secondary, input })
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let retained = ctl.phase == ExecutionPhase::Retained;
        if retained {
            self.checkpoint_rewind();
        }
        let result = self.advance_field(ctl, out.audio);
        let finished = match &result {
            RunOutcome::FrameDone => true,
            RunOutcome::Stopped(stop) => stop.field_finalized,
        };
        let done = finished && retained;
        if done {
            self.checkpoint_rewind();
        }
        let predicted = ctl.video
            && done
            && self.claim.is_none()
            && !self.debug.is_observing()
            && self.digests.is_some()
            && self.run_ahead.is_some_and(|depth| self.predict(depth));

        let this: &'frame Self = self;
        out.video = if !ctl.video || !finished {
            VideoOut::None
        } else if predicted {
            this.prediction
                .as_ref()
                .and_then(|p| p.picture.frame())
                .map_or(VideoOut::None, VideoOut::Software)
        } else {
            this.picture
                .frame()
                .map_or(VideoOut::None, VideoOut::Software)
        };
        result
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.save_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(input) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, input)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let ipl = self.effective_ipl();
        let firmware = SnesFirmwareClass::from_ipl(ipl);
        let mut options = vec![
            (
                SNES_BOARD_KEY.into(),
                self.debug.system.snes_board().name().into(),
            ),
            (SNES_IPL_KEY.into(), firmware.as_str().into()),
            (
                SNES_PORT1_KEY.into(),
                peripheral_key(self.identity.peripherals[0]).into(),
            ),
            (
                SNES_PORT2_KEY.into(),
                peripheral_key(self.identity.peripherals[1]).into(),
            ),
            (
                "snes.normalized_media_sha256".into(),
                hex32(&self.debug.system.snes_media_digest()),
            ),
        ];
        for opt in &self.machine_altering_options {
            options.push((opt.clone(), "on".into()));
        }
        let mut enhancements = Vec::new();
        if self.machine_altering_active() || firmware == SnesFirmwareClass::OpenIpl {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        IntegrityReport {
            options,
            hacks: Vec::new(),
            enhancements,
        }
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.debug.take_guest_diagnostics()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        // An integrity claim refuses the debugger, as on the other systems.
        self.claim.is_none().then_some(&mut self.debug)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for SnesSession {
    fn categories(&self) -> &[OptionCategory] {
        &self.option_categories
    }

    fn schema(&self) -> &[OptionDef] {
        &self.option_defs
    }

    fn value(&self, key: &str) -> Option<&str> {
        match key {
            SNES_REGION_KEY => Some(if self.debug.system.snes_board().pal() {
                "pal"
            } else {
                "ntsc-u"
            }),
            SNES_BOARD_KEY => Some(self.debug.system.snes_board().name()),
            SNES_RUN_AHEAD_KEY => Some(match self.run_ahead.map(NonZeroU8::get) {
                None => "0",
                Some(1) => "1",
                Some(_) => "2",
            }),
            SNES_PORT1_KEY => Some(peripheral_key(self.identity.peripherals[0])),
            SNES_PORT2_KEY => Some(if self.debug.system.snes_xband_keyboard_attached() {
                "xband-keyboard"
            } else {
                peripheral_key(self.identity.peripherals[1])
            }),
            SNES_IPL_KEY => Some(SnesFirmwareClass::from_ipl(self.effective_ipl()).as_str()),
            SNES_XBAND_OFFLINE_MODEM_KEY => Some(
                if self
                    .debug
                    .system
                    .snes_xband_boot_identity()
                    .is_none_or(|id| id.offline_modem)
                {
                    "on"
                } else {
                    "off"
                },
            ),
            _ => None,
        }
    }
}

impl PortSet for SnesSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        match port {
            0 => self.port_devices.get(..2).unwrap_or_default(),
            1 => &self.port_devices,
            _ => &[],
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        if port == 1 && self.debug.system.snes_xband_keyboard_attached() {
            return Some(SNES_XBAND_KEYBOARD);
        }
        let kind = self
            .debug
            .system
            .snes_peripheral(usize::try_from(port).ok()?)?;
        PERIPHERALS
            .iter()
            .find(|row| row.0 == kind)
            .map(|row| row.1)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port == 1 && device == SNES_XBAND_KEYBOARD {
            if !self.debug.system.snes_has_xband() {
                return Err(ControlError::Unsupported);
            }
            if self.claim == Some(IntegrityClaim::Verify) {
                return Err(ControlError::Refused);
            }
            let _ = self.debug.system.snes_set_xband_keyboard(true);
            self.refresh_identity();
            self.cold_boot_invalidated = true;
            return Ok(());
        }
        let port = u8::try_from(port).map_err(|_| ControlError::Unsupported)?;
        let kind = PERIPHERALS
            .iter()
            .find(|row| row.1 == device)
            .map(|row| row.0)
            .ok_or(ControlError::Unsupported)?;
        self.submit_input(self.cut(), SnesInputEvent::Peripheral { port, kind })
            .map_err(|err| {
                if err == EventError::Refused {
                    ControlError::Refused
                } else {
                    ControlError::Unsupported
                }
            })
    }

    fn keyboard_capacity(&self, port: u32) -> usize {
        if port == 1 && self.debug.system.snes_xband_keyboard_attached() {
            XBAND_KEYBOARD_QUEUE_CAP.saturating_sub(self.debug.system.snes_xband_keyboard_queued())
                / 3
        } else {
            0
        }
    }
}

impl MemoryMap for SnesSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const WRAM: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"WRAM")),
            start: 0x7E_0000,
            len: 0x2_0000,
            read_only: true,
            big_endian: false,
        };
        const SRAM: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"SRAM")),
            start: 0,
            len: 0x8_0000,
            read_only: true,
            big_endian: false,
        };
        const ARAM: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"ARAM")),
            start: 0,
            len: 0x1_0000,
            read_only: true,
            big_endian: false,
        };
        &[WRAM, SRAM, ARAM]
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        match region {
            0 => Some(self.debug.system.snes_memory(Memory::Wram)),
            1 => Some(self.debug.system.snes_memory(Memory::Sram)),
            2 => Some(self.debug.system.snes_memory(Memory::Aram)),
            _ => None,
        }
    }
}

/// Option schema exposed by [`SnesSession`].
#[must_use]
#[allow(clippy::too_many_lines)] // Complete SNES option schema table.
pub fn snes_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let categories = vec![
        OptionCategory {
            key: "general".into(),
            label: "General".into(),
            description: "Console region, named motherboard revision, IPL boot ROM, and run-ahead."
                .into(),
        },
        OptionCategory {
            key: "controls".into(),
            label: "Controls".into(),
            description: "SNES controller ports and Port-2 Super Multitap.".into(),
        },
        OptionCategory {
            key: "video".into(),
            label: "Video".into(),
            description: "Picture presentation.".into(),
        },
    ];
    let mut board_values = vec![OptionValue {
        key: "auto".into(),
        label: "Auto (from region)".into(),
    }];
    board_values.extend(
        [
            (
                Board::Ntsc3Chip213,
                "ntsc-3chip-213 (NTSC 3-chip 2/1/3, 32 kHz)",
            ),
            (
                Board::Ntsc3Chip21332040,
                "ntsc-3chip-213-32040 (NTSC 3-chip 2/1/3, 32.04 kHz)",
            ),
            (
                Board::NtscShvc111,
                "ntsc-shvc-111 (NTSC SHVC 1/1/1, 32 kHz)",
            ),
            (
                Board::NtscShvc211,
                "ntsc-shvc-211 (NTSC SHVC 2/1/1, 32 kHz)",
            ),
            (
                Board::Ntsc3Chip212,
                "ntsc-3chip-212 (NTSC 3-chip 2/1/2, 32 kHz)",
            ),
            (
                Board::Ntsc1Chip213,
                "ntsc-1chip-213 (NTSC 1CHIP 2/1/3, 32 kHz)",
            ),
            (Board::NtscJr213, "ntsc-jr-213 (NTSC Jr. 2/1/3, 32 kHz)"),
            (
                Board::Pal3Chip213,
                "pal-3chip-213 (PAL 3-chip 2/1/3, 32 kHz)",
            ),
            (
                Board::Pal3Chip21332040,
                "pal-3chip-213-32040 (PAL 3-chip 2/1/3, 32.04 kHz)",
            ),
            (
                Board::Pal1Chip213,
                "pal-1chip-213 (PAL 1CHIP 2/1/3, 32 kHz)",
            ),
        ]
        .into_iter()
        .map(|(board, label)| OptionValue {
            key: board.name().into(),
            label: label.into(),
        }),
    );
    let defs = vec![
        OptionDef {
            key: SNES_REGION_KEY.into(),
            label: "Region".into(),
            description: "Console region and default TV standard when Board revision is Auto."
                .into(),
            category: Some("general".into()),
            values: vec![
                OptionValue {
                    key: "auto".into(),
                    label: "Auto (from cartridge)".into(),
                },
                OptionValue {
                    key: "ntsc-u".into(),
                    label: "NTSC-U (North America)".into(),
                },
                OptionValue {
                    key: "ntsc-j".into(),
                    label: "NTSC-J (Japan)".into(),
                },
                OptionValue {
                    key: "pal".into(),
                    label: "PAL (Europe / Australia)".into(),
                },
            ],
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: SNES_BOARD_KEY.into(),
            label: "Board revision".into(),
            description: "Named retail motherboard and APU ceramic-resonator profile.".into(),
            category: Some("general".into()),
            values: board_values,
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: SNES_IPL_KEY.into(),
            label: "S-SMP IPL boot ROM".into(),
            description: "Built-in Open IPL is the default for ordinary play. Stock IPL uses the verified 64-byte Sony S-SMP IPL dump in Settings → BIOS and is required for Hardcore, Ranked, and Verify."
                .into(),
            category: Some("general".into()),
            values: vec![
                OptionValue {
                    key: "open-ipl".into(),
                    label: "Open IPL (built-in default)".into(),
                },
                OptionValue {
                    key: "stock-ipl".into(),
                    label: "Stock IPL (verified 64-byte dump)".into(),
                },
            ],
            default: "open-ipl".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: SNES_XBAND_OFFLINE_MODEM_KEY.into(),
            label: "XBAND offline modem".into(),
            description: "Supply disconnected Rockwell modem status bits so SNES XBAND reaches its offline UI without dial-up hardware (HACK-0022; refused under integrity claims)."
                .into(),
            category: Some("general".into()),
            values: vec![
                OptionValue {
                    key: "on".into(),
                    label: "On (offline mode)".into(),
                },
                OptionValue {
                    key: "off".into(),
                    label: "Off (hardware idle)".into(),
                },
            ],
            default: "on".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::MachineAltering),
        },
        port_option(false),
        port_option(true),
        OptionDef {
            key: SNES_RUN_AHEAD_KEY.into(),
            label: "Run-ahead".into(),
            description: "Predict fields ahead to reduce input latency (suspended under integrity claims)."
                .into(),
            category: Some("general".into()),
            values: vec![
                OptionValue {
                    key: "0".into(),
                    label: "Off".into(),
                },
                OptionValue {
                    key: "1".into(),
                    label: "1 field".into(),
                },
                OptionValue {
                    key: "2".into(),
                    label: "2 fields".into(),
                },
            ],
            default: "0".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::InformedPresentation),
        },
    ];
    (categories, defs)
}

fn hex32(bytes: &[u8; 32]) -> String {
    use core::fmt::Write as _;
    let mut out = String::with_capacity(64);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

// SPDX-License-Identifier: MPL-2.0
//! Native Neo Geo AES and MVS cartridge session (ADR-0021, F-NG-SESSION).
//!
//! Follows the Neo Geo CD session (`crates/top-session/src/ngcd.rs`) and the
//! Neo Geo Pocket session (`crates/top-session/src/ngp.rs`):
//!
//! - Field delivery on each board's own clock grid (`NgMvs` or `NgAes`), with
//!   `vid2` and `aud1` digests for every complete aligned field.
//! - Savestates (`Positional` at any cut, `File` and named slots at field
//!   cuts, private `Slot` rollbacks) staged before commit so a failed load
//!   leaves the machine and every durable image intact.
//! - Rewind (`crate::history`) and speculative run-ahead in a private
//!   slot that never confirms durable writes.
//! - Movies ([`NeoGeoMovie`]) carrying the `File` checkpoint, sealed RTC seed
//!   (MVS), cabinet/card boot seals, and accepted timestamped [`Input`]s.
//! - Durable persistence wired directly to [`NeoGeoSaves`] (F-NG-PERSIST):
//!   confirmed cuts only, with external restores detaching all keys
//!   permanently to session-private working copies. Rewind inside one launch
//!   stays on the session's lineage (ADR-0021 "Durable storage" rule 4,
//!   amended 2026-12-25).
//! - One session gate (plan D10, ADR-0005) covering probes, GDB, memory and
//!   register mutation, cheats, region-patched cartridges, Debug DIPs and the
//!   YM2610 sound-command player. RAM codes (`top_cheats::System::NeoGeo`)
//!   apply per field into canonical 68000 work RAM (`$100000..=$10FFFF`,
//!   big-endian words) through [`NeoGeoDebugExt::neogeo_debug_write_memory`].
//! - Side-effect-free `RetroAchievements` memory map over the 64 KiB 68000 work
//!   RAM (`achievements` module, issue #960); content identification stays
//!   separate in `top-content::neogeo::achievements`.

use alloc::{boxed::Box, format, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use top_core::neogeo::prelude::*;
use top_core::{
    Play, ProfiledPlay, Slot, SubmitError, System, av,
    neogeo::{
        Board, CabinetBoot, CabinetSeal, CardBoot, CardSeal, Cartridge, ControllerKind, Firmware,
        Input, NeoGeo, NeoGeoMachine, NeoGeoMemoryWrite, NeoGeoTimebase, NeoGeoWriteSpace,
        StemMask, TvStandard, VIDEO_HEIGHT, VIDEO_PAL_HEIGHT, VIDEO_WIDTH, board::MEMCARD_BYTES,
    },
    profile::{Callbacks, Hooks, SampleState, Stage},
};
use top_host_api::clock::{ClockAct, ClockReading, ClockSource, ClockValue, full_year};
use top_host_api::{
    AddressSpace, Aperture, AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, DebugError,
    DeviceFault, DevicePath, Diagnostic, Effect, EffectKind, EnhancementClass, EventError,
    ExecutionPhase, FieldInfo, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport,
    LayerTap, Level, MemoryDescriptor, MemoryMap, Message, MessageLevel, MessageTarget,
    MessageType, OptionCategory, OptionDef, OptionSet, OptionValue, Parity, PcmBatch, PixelFormat,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, SourceId,
    StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
    VideoStandard, controls::admit_path,
};

use crate::{
    FrameDigests, IntegrityClaim, MovieInput, NeoGeoSaves, NeoGeoStart, NgcdPresentation, Pcm,
    debug::neo::NeoDebugger,
    neogeo_persist::{BiosChangeNotice, Confirm, Notice, Outcome},
    neogeo_saves::RtcSeed,
    state::Buffer,
    system::stopped,
};

mod achievements;
#[cfg(test)]
mod achievements_tests;
pub(crate) mod cdl;
pub(crate) mod cycles;
mod debug;
pub(crate) mod mapping;
mod state;
#[cfg(test)]
mod tests;

pub use achievements::{
    NEOGEO_ACHIEVEMENT_CONSOLE_ID, NEOGEO_ACHIEVEMENT_GUEST_BASE, NEOGEO_ACHIEVEMENT_LEN,
    neogeo_achievement_guest, neogeo_achievement_offset,
};

#[allow(clippy::cast_possible_truncation)] // The board aperture is 320x224.
const DIMENSIONS: (u32, u32) = (VIDEO_WIDTH as u32, VIDEO_HEIGHT as u32);
const WIDTH: u32 = DIMENSIONS.0;
const HEIGHT: u32 = DIMENSIONS.1;
#[allow(clippy::cast_possible_truncation)] // The PAL aperture is 320x256.
const PAL_HEIGHT: u32 = VIDEO_PAL_HEIGHT as u32;
const ASPECT: Ratio = ratio(4, 3);
const PCM_RATE: Ratio = ratio(48_000, 1);
const JOYPAD: u32 = 1;

/// Standard Neo Geo two-player joystick device ID (`PortSet`).
pub const NEOGEO_JOYPAD: u32 = JOYPAD;
/// Arcade mahjong panel device ID on port 0 (S-NG-MVS quirk 16, U-2463).
pub const NEOGEO_MAHJONG: u32 = 259;
/// Irritating Maze trackball device ID on port 0 (mouse binding, quirk 17, U-2462).
pub const NEOGEO_IRRMAZE_TRACKBALL: u32 = 2;
/// `kizuna4p` `NEO-FTC1B` four-player splitter device ID (quirk 18, U-2461).
pub const NEOGEO_KIZUNA_4P: u32 = 257;
/// Pop 'n Bounce dial device ID (quirk 19, U-2464).
pub const NEOGEO_POPBOUNCE_DIAL: u32 = 5;

/// Special controller wiring (`"standard"`, `"mahjong"`, `"irrmaze"`,
/// `"kizuna4p"`, `"popbounce-dial"`). Takes effect on load.
pub const NEOGEO_CONTROLLER_KEY: &str = "neogeo_controller";

/// Stable host option key for Neo Geo cartridge run-ahead depth.
pub const NEOGEO_RUN_AHEAD_KEY: &str = "neogeo_run_ahead";
/// Board variant choice (`"auto"` or a `BoardVariant::key()` slug).
pub const NEOGEO_BOARD_KEY: &str = "neogeo_board";
/// BIOS region preference (`"auto"`, `"europe"`, `"usa"`, `"japan"`, `"asia"`).
pub const NEOGEO_REGION_KEY: &str = "neogeo_region";
/// BIOS selection (`"auto"`, `"stock"`, `"universe"`, `"debug"`).
pub const NEOGEO_BIOS_KEY: &str = "neogeo_bios";
/// MVS uPD4990A RTC clock policy (`"host"` or `"fixed"`).
pub const NEOGEO_RTC_KEY: &str = "neogeo_rtc";
/// Boot-class MVS DIP SW1 (bit 0): setting mode at boot.
pub const NEOGEO_DIP_SETTING_KEY: &str = "neogeo_dip_setting";
/// Boot-class MVS DIP SW2 (bit 1): coin chutes / VS cabinet.
pub const NEOGEO_DIP_CHUTES_KEY: &str = "neogeo_dip_chutes";
/// Boot-class MVS DIP SW3 (bit 2): joystick / mahjong panel.
pub const NEOGEO_DIP_CONTROLLER_KEY: &str = "neogeo_dip_controller";
/// Boot-class MVS DIP SW4–5 (bits 3–4): link cabinet ID (`"0"`..=`"3"`).
pub const NEOGEO_DIP_COMM_ID_KEY: &str = "neogeo_dip_comm_id";
/// Boot-class MVS DIP SW6 (bit 5): multi-play link enable.
pub const NEOGEO_DIP_LINK_KEY: &str = "neogeo_dip_link";
/// Live-class MVS DIP SW7 (bit 6): free play.
pub const NEOGEO_DIP_FREE_PLAY_KEY: &str = "neogeo_dip_free_play";
/// Live-class MVS DIP SW8 (bit 7): freeze (software stop mode).
pub const NEOGEO_DIP_FREEZE_KEY: &str = "neogeo_dip_freeze";
/// Presentation-only 304-px horizontal crop (trims 8 px per side, ADR-0005).
pub const NEOGEO_CROP_304_KEY: &str = "neogeo_crop_304";

const UNIVERSE_CLAIM_REFUSAL: &str = "Universe BIOS is refused under Hardcore, Ranked, and Verify because its guest menu can enable cheats after boot.";
const DIAGNOSTIC_CLAIM_REFUSAL: &str = "Diagnostic firmware, board overrides, and region overrides are refused under Hardcore, Ranked, and Verify.";
const UNQUALIFIED_CLAIM_REFUSAL: &str =
    "Unqualified firmware or cartridge rows are refused under Hardcore, Ranked, and Verify.";
const ENHANCED_CLAIM_REFUSAL: &str =
    "Machine-altering enhancements are refused under Hardcore, Ranked, and Verify.";
const USER_RTC_CLAIM_REFUSAL: &str =
    "A user-entered RTC seed is refused under Hardcore and Ranked (Verify admits and records it).";
const CHEAT_CLAIM_REFUSAL: &str =
    "Active cheats or patches are refused under Hardcore, Ranked, and Verify.";

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

pub(crate) const fn board_time(board: Board, edge: u64) -> Time {
    match board {
        Board::Mvs => Time::ng_mvs(edge),
        Board::Aes => Time::ng_aes(edge),
    }
}

/// Firmware admission class for ADR-0005 / ADR-0021 integrity claims.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoGeoFirmwareClass {
    /// Stock SNK system firmware on a qualified row.
    Stock,
    /// Third-party Universe BIOS (all versions refused by integrity claims).
    Universe,
    /// Diagnostic BIOS (`neodebug.rom`) or explicit override.
    DiagnosticOverride,
    /// Identified-only or unqualified board/BIOS/crystal row.
    Unqualified,
}

impl NeoGeoFirmwareClass {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Universe => "universe",
            Self::DiagnosticOverride => "diagnostic",
            Self::Unqualified => "unqualified",
        }
    }
}

/// Immutable cold-boot settings resolved for a live Neo Geo cartridge session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedNeoGeoSettings {
    pub board: Board,
    pub firmware_class: NeoGeoFirmwareClass,
    pub recipe_supported: bool,
    pub enhanced_options: bool,
}

impl ResolvedNeoGeoSettings {
    #[must_use]
    pub const fn new(board: Board, firmware_class: NeoGeoFirmwareClass) -> Self {
        Self {
            board,
            firmware_class,
            recipe_supported: true,
            enhanced_options: false,
        }
    }

    /// Check ADR-0005 / ADR-0021 admission for `Hardcore`, `Ranked`, or `Verify`.
    #[must_use]
    pub const fn claim_refusal_reason(&self) -> Option<&'static str> {
        if self.enhanced_options {
            return Some(ENHANCED_CLAIM_REFUSAL);
        }
        if !self.recipe_supported {
            return Some(UNQUALIFIED_CLAIM_REFUSAL);
        }
        match self.firmware_class {
            NeoGeoFirmwareClass::Stock => {}
            NeoGeoFirmwareClass::Universe => return Some(UNIVERSE_CLAIM_REFUSAL),
            NeoGeoFirmwareClass::DiagnosticOverride => return Some(DIAGNOSTIC_CLAIM_REFUSAL),
            NeoGeoFirmwareClass::Unqualified => return Some(UNQUALIFIED_CLAIM_REFUSAL),
        }
        None
    }

    #[must_use]
    pub fn option_schema(&self) -> (Vec<OptionCategory>, Vec<OptionDef>) {
        neogeo_option_schema()
    }
}

/// Build the per-system Settings schema for Neo Geo AES/MVS cartridges.
///
/// Options use PR #1244's `general` and `video` tabs. Boot-class MVS DIPs
/// (SW1–SW6) take effect on load; live-class DIPs (SW7 Free play, SW8 Freeze)
/// and the 304-px presentation crop apply immediately without restart.
#[must_use]
#[allow(clippy::too_many_lines)] // Keep the option definitions in display order.
pub fn neogeo_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let val = |key: &str, label: &str| OptionValue {
        key: key.into(),
        label: label.into(),
    };
    let on_off = || vec![val("off", "Off"), val("on", "On")];
    let opt = |key: &str,
               label: &str,
               description: &str,
               category: &str,
               values: Vec<OptionValue>,
               default: &str,
               cold: bool,
               enhancement: EnhancementClass| OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: Some(category.into()),
        values,
        default: default.into(),
        takes_effect_on_load: cold,
        enhancement: Some(enhancement),
    };
    let categories = vec![
        OptionCategory {
            key: "general".into(),
            label: "General".into(),
            description: "Board, BIOS, region, clock, DIP switches, and run-ahead. Add firmware files in the BIOS section above.".into(),
        },
        OptionCategory {
            key: "video".into(),
            label: "Video".into(),
            description: "Presentation settings for the Neo Geo picture (ADR-0005).".into(),
        },
    ];
    let defs = vec![
        opt(
            NEOGEO_REGION_KEY,
            "Region",
            "Preferred BIOS region. Auto uses the world/Europe BIOS (sp-s2.sp1 on MVS, neo-epo.bin on AES).",
            "general",
            vec![
                val("auto", "Auto (World / Europe)"),
                val("europe", "Europe"),
                val("usa", "USA"),
                val("japan", "Japan"),
                val("asia", "Asia"),
            ],
            "auto",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_BIOS_KEY,
            "BIOS",
            "Stock SNK firmware, Universe BIOS (refused by integrity claims), or the AES development ROM.",
            "general",
            vec![
                val("auto", "Auto (stock preferred)"),
                val("stock", "Stock SNK BIOS"),
                val("universe", "Universe BIOS"),
                val("debug", "Development BIOS (AES only)"),
            ],
            "auto",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_RTC_KEY,
            "Clock",
            "MVS uPD4990A battery calendar seed at cold boot. Ignored on AES (no calendar chip).",
            "general",
            vec![
                val("host", "Host clock"),
                val("fixed", "Fixed (2026-01-01)"),
            ],
            "host",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_DIP_FREE_PLAY_KEY,
            "Free play (DIP SW7 · Live)",
            "MVS live-class switch. Applies immediately without restarting.",
            "general",
            on_off(),
            "off",
            false,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_DIP_FREEZE_KEY,
            "Freeze (DIP SW8 · Live)",
            "MVS live-class software stop mode. Applies immediately without restarting.",
            "general",
            on_off(),
            "off",
            false,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_DIP_SETTING_KEY,
            "Service menu at boot (DIP SW1 · Boot)",
            "MVS boot-class switch. Enters the BIOS settings menu on the next boot.",
            "general",
            on_off(),
            "off",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_DIP_CHUTES_KEY,
            "Coin chutes / VS cabinet (DIP SW2 · Boot)",
            "MVS boot-class switch. Applies on the next boot.",
            "general",
            vec![
                val("off", "Normal (1/2 chutes)"),
                val("on", "VS / 2/4 chutes"),
            ],
            "off",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_DIP_CONTROLLER_KEY,
            "Controller panel (DIP SW3 · Boot)",
            "MVS boot-class switch. Applies on the next boot.",
            "general",
            vec![val("off", "Joystick"), val("on", "Mahjong panel")],
            "off",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_DIP_COMM_ID_KEY,
            "Link cabinet ID (DIP SW4–5 · Boot)",
            "MVS boot-class switch for multi-play cabinets. Applies on the next boot.",
            "general",
            vec![
                val("0", "Cabinet 1"),
                val("1", "Cabinet 2"),
                val("2", "Cabinet 3"),
                val("3", "Cabinet 4"),
            ],
            "0",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_DIP_LINK_KEY,
            "Link enable (DIP SW6 · Boot)",
            "MVS boot-class switch enabling multi-play link. Applies on the next boot.",
            "general",
            on_off(),
            "off",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_CONTROLLER_KEY,
            "Controller wiring",
            "MVS special controller peripheral: standard joysticks, mahjong panel (port 1), Irritating Maze trackball, kizuna4p NEO-FTC1B splitter, or Pop 'n Bounce dial.",
            "general",
            vec![
                val("standard", "Standard joysticks"),
                val("mahjong", "Mahjong panel (port 1)"),
                val("irrmaze", "Irritating Maze trackball"),
                val("kizuna4p", "Kizuna 4P adapter (NEO-FTC1B)"),
                val("popbounce-dial", "Pop 'n Bounce dial"),
            ],
            "standard",
            true,
            EnhancementClass::Configuration,
        ),
        opt(
            NEOGEO_RUN_AHEAD_KEY,
            "Run-ahead",
            "Predict future fields in a private slot to reduce input latency.",
            "general",
            vec![val("0", "Off"), val("1", "1 frame"), val("2", "2 frames")],
            "0",
            false,
            EnhancementClass::InformedPresentation,
        ),
        opt(
            NEOGEO_CROP_304_KEY,
            "304 px crop",
            "Crop 8 pixels from each side while keeping all 224 NTSC or 256 PAL lines. Core raster and timing stay unchanged.",
            "video",
            on_off(),
            "off",
            false,
            EnhancementClass::FinalPresentation,
        ),
    ];
    (categories, defs)
}

/// Immutable replay and compatibility identity for a Neo Geo cartridge session
/// (ADR-0021 D8).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoGeoReplayIdentity {
    pub machine: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub board: Board,
    pub firmware_digests: [[u8; 32]; 4],
    pub cabinet_seal: Option<CabinetSeal>,
    pub card_seal: CardSeal,
    pub rtc_seed: Option<RtcSeed>,
    pub firmware_class: NeoGeoFirmwareClass,
}

/// One accepted timestamped host input inside a [`NeoGeoMovie`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoGeoMovieEntry {
    /// The cut the session stood at when it accepted the input.
    pub cut: Time,
    /// The board-grid tick the input takes effect at.
    pub at: Time,
    pub input: MovieInput<Input>,
}

/// An input recording for a Neo Geo cartridge session (ADR-0021 D8/D9).
///
/// Carries the starting `File` checkpoint, the sealed MVS RTC seed (when MVS),
/// the sealed cabinet and card boot inputs, and the accepted inputs in order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoGeoMovie {
    checkpoint: Vec<u8>,
    pub board: Board,
    /// Sealed uPD4990A seed recorded in the movie header (`Some` on MVS, `None` on AES).
    pub rtc_seed: Option<RtcSeed>,
    pub cabinet_seal: Option<CabinetSeal>,
    pub card_seal: CardSeal,
    pub entries: Vec<NeoGeoMovieEntry>,
}

impl NeoGeoMovie {
    /// Restore the starting cut into `session`, verifying that the board,
    /// sealed RTC seed, cabinet seal and card seal all agree before touching
    /// the machine.
    ///
    /// # Errors
    /// Refuses a mismatched board, RTC seed, cabinet seal, card seal, or an
    /// incompatible/corrupt checkpoint.
    pub fn restore_start(&self, session: &mut NeoGeoSession) -> Result<(), StateError> {
        if self.board != session.board()
            || self.rtc_seed != session.identity.rtc_seed
            || self.cabinet_seal != session.identity.cabinet_seal
            || self.card_seal != session.identity.card_seal
        {
            return Err(StateError::Incompatible);
        }
        session.load_state(StateContext::File, StateSource::Bytes(&self.checkpoint))
    }

    /// Feed every input accepted at `session.cut()`, advancing `cursor`.
    /// Call once before advancing each field.
    ///
    /// # Errors
    /// Reports an input the session refuses, a mismatched sealed header under
    /// `Verify`, or an entry whose cut the session has already passed.
    pub fn replay_due(
        &self,
        session: &mut NeoGeoSession,
        cursor: &mut usize,
    ) -> Result<(), EventError> {
        if session.integrity_claim == Some(IntegrityClaim::Verify)
            && (self.board != session.board()
                || self.rtc_seed != session.identity.rtc_seed
                || self.cabinet_seal != session.identity.cabinet_seal
                || self.card_seal != session.identity.card_seal)
        {
            return Err(EventError::Refused);
        }
        let cut = session.cut();
        while let Some(entry) = self.entries.get(*cursor) {
            match entry.cut.edge.cmp(&cut.edge) {
                core::cmp::Ordering::Less => return Err(EventError::Past),
                core::cmp::Ordering::Greater => break,
                core::cmp::Ordering::Equal => {
                    match entry.input {
                        MovieInput::Board(input) => {
                            session.submit_input_inner(entry.at, input, false)?;
                        }
                        MovieInput::Clock(act) => session.change_clock(act, false)?,
                    }
                    *cursor += 1;
                }
            }
        }
        Ok(())
    }
}

#[allow(clippy::struct_excessive_bools)] // Independent session, cheat and integrity flags.
pub struct NeoGeoSession {
    pub(crate) system: System<NeoGeo>,
    pub(crate) states: Box<state::States>,
    recovery: Box<Slot<NeoGeoMachine>>,
    /// Endpoint check for an armed stoppable run, allocated on the first one.
    endpoint: Option<Box<Slot<NeoGeoMachine>>>,
    pub(crate) debug: NeoDebugger,
    prediction: Option<Box<Prediction>>,
    run_ahead: Option<NonZeroU8>,
    picture: Picture,
    pcm: Pcm,
    profiling: Option<Callbacks>,
    digests: Option<FrameDigests>,
    pub(crate) saves: Option<NeoGeoSaves>,
    bios_change: Option<BiosChangeNotice>,
    save_anchor: u64,
    confirmable: Option<Time>,
    speculative: bool,
    movie: Option<NeoGeoMovie>,
    cheats: top_cheats::Patches,
    cheats_active: bool,
    patched_rom: bool,
    identity: NeoGeoReplayIdentity,
    settings: ResolvedNeoGeoSettings,
    option_categories: Vec<OptionCategory>,
    option_defs: Vec<OptionDef>,
    pub(crate) integrity_claim: Option<IntegrityClaim>,
    pub(crate) cold_boot_invalidated: bool,
    claim_ended_reason: Option<&'static str>,
    info: CoreInfo,
    caps: SessionCaps,
    ports: [[PortDevice; 1]; 2],
    jamma: bool,
    start_select: u8,
    extra_starts: u8,
    pad_pressed: [u8; 4],
    mahjong_rows: [u8; 3],
    dial_prev: [Option<u8>; 2],
}

impl NeoGeoSession {
    /// Boot a Neo Geo cartridge session without a durable persistence store.
    ///
    /// # Errors
    /// Rejects invalid firmware, cartridge regions, or cabinet/card boot inputs.
    pub fn boot(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
    ) -> Result<Self, top_core::neogeo::BootError> {
        let system = System::neogeo_boot(board, firmware, cartridge, NonZeroU64::MIN)?;
        Ok(Self::from_neogeo_system(system))
    }

    /// Boot a Neo Geo cartridge session with cabinet/card boot inputs and
    /// explicit resolved settings.
    ///
    /// # Errors
    /// Rejects invalid firmware, cartridge regions, or cabinet/card boot inputs.
    pub fn boot_with_options(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        rtc_seed: Option<RtcSeed>,
        settings: ResolvedNeoGeoSettings,
    ) -> Result<Self, top_core::neogeo::BootError> {
        let system =
            System::neogeo_boot_with(board, firmware, cartridge, cabinet, card, NonZeroU64::MIN)?;
        Ok(Self::build(system, None, None, rtc_seed, settings))
    }

    /// Boot a Neo Geo cartridge session backed by a [`NeoGeoStart`] returned
    /// by [`crate::neogeo_open_saves`].
    ///
    /// # Errors
    /// Rejects invalid firmware, cartridge regions, or cabinet/card boot inputs.
    pub fn boot_with_saves(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        start: NeoGeoStart,
        settings: ResolvedNeoGeoSettings,
    ) -> Result<Self, top_core::neogeo::BootError> {
        let system = System::neogeo_boot_with(
            board,
            firmware,
            cartridge,
            &start.cabinet,
            &start.card,
            NonZeroU64::MIN,
        )?;
        Ok(Self::build(
            system,
            Some(start.saves),
            start.bios_change,
            start.rtc_seed,
            settings,
        ))
    }

    /// Boot an explicit [`top_core::neogeo::BoardVariant`] row backed by a
    /// [`NeoGeoStart`] returned by [`crate::neogeo_open_saves`].
    ///
    /// # Errors
    /// Rejects unavailable variants, cabinet/card mismatches, invalid firmware,
    /// or cartridge regions that exceed their bus.
    pub fn boot_variant_with_saves(
        variant: top_core::neogeo::BoardVariant,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        start: NeoGeoStart,
        settings: ResolvedNeoGeoSettings,
    ) -> Result<Self, top_core::neogeo::BootError> {
        Self::boot_variant_with_controller_and_saves(
            variant,
            ControllerKind::Standard,
            firmware,
            cartridge,
            start,
            settings,
        )
    }

    /// Boot an explicit [`top_core::neogeo::BoardVariant`] row with an MVS
    /// special controller wiring backed by a [`NeoGeoStart`] returned by
    /// [`crate::neogeo_open_saves`] (I-NG-PAD2 #931).
    ///
    /// # Errors
    /// Same as [`Self::boot_variant_with_saves`], plus
    /// [`top_core::neogeo::BootError::Controller`] if the peripheral does not
    /// fit the selected board or variant.
    pub fn boot_variant_with_controller_and_saves(
        variant: top_core::neogeo::BoardVariant,
        controller: ControllerKind,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        start: NeoGeoStart,
        settings: ResolvedNeoGeoSettings,
    ) -> Result<Self, top_core::neogeo::BootError> {
        let system = System::neogeo_boot_variant_with_controller(
            variant,
            controller,
            firmware,
            cartridge,
            &start.cabinet,
            &start.card,
            NonZeroU64::MIN,
        )?;
        Ok(Self::build(
            system,
            Some(start.saves),
            start.bios_change,
            start.rtc_seed,
            settings,
        ))
    }

    /// Boot an explicit [`top_core::neogeo::BoardVariant`] with up to 6
    /// cartridge slots backed by a [`NeoGeoStart`] returned by
    /// [`crate::neogeo_open_saves`] (I-NG-SLOTS1, #927).
    ///
    /// # Errors
    /// Rejects unavailable variants, slot-count overflows, cabinet/card
    /// mismatches, invalid firmware, or cartridge regions that exceed their bus.
    pub fn boot_slots_with_saves(
        variant: top_core::neogeo::BoardVariant,
        firmware: Firmware,
        cartridges: &[Option<Cartridge>],
        start: NeoGeoStart,
        cart_rams: &[top_core::neogeo::CartRamBoot],
        settings: ResolvedNeoGeoSettings,
    ) -> Result<Self, top_core::neogeo::BootError> {
        let system = System::neogeo_boot_slots(
            variant,
            firmware,
            cartridges,
            &start.cabinet,
            &start.card,
            cart_rams,
            NonZeroU64::MIN,
        )?;
        Ok(Self::build(
            system,
            Some(start.saves),
            start.bios_change,
            start.rtc_seed,
            settings,
        ))
    }

    /// Active cartridge slot index (`0..slot_count`).
    #[must_use]
    pub fn active_slot(&self) -> u8 {
        self.system.neogeo_active_slot()
    }

    /// Number of cartridge slots on this board (`1`, `2`, `4`, or `6`).
    #[must_use]
    pub fn slot_count(&self) -> u8 {
        self.system.neogeo_slot_count()
    }

    /// Current LED displays and EL marquee state (S-NG-MVS slots).
    #[must_use]
    pub fn slot_displays(&self) -> top_core::neogeo::slots::SlotDisplays {
        self.system.neogeo_slot_displays()
    }

    /// Current active-low MVS hard DIP byte (or `0xFF` on AES).
    #[must_use]
    pub fn current_dips(&self) -> u8 {
        self.system.neogeo_debug_system().dips
    }

    /// Toggle one live-class MVS hard DIP bit (SW7 Free play = bit 6,
    /// SW8 Freeze = bit 7). Active low: `on = true` clears the bit.
    ///
    /// # Errors
    /// Rejects AES boards, boot-class bits, or full input queues.
    pub fn set_live_dip_bit(&mut self, bit: u8, on: bool) -> Result<(), EventError> {
        if self.board() != Board::Mvs {
            return Err(EventError::Unsupported);
        }
        let mask = match bit {
            6 => top_core::neogeo::mvs::DIP_FREE_PLAY,
            7 => top_core::neogeo::mvs::DIP_FREEZE,
            _ => return Err(EventError::Unsupported),
        };
        let current = self.current_dips();
        let next = if on { current & !mask } else { current | mask };
        let at = self.cut();
        self.submit_input(at, Input::Dips(next))
    }

    /// Whether a memory card is currently inserted in the slot.
    #[must_use]
    pub fn card_inserted(&self) -> bool {
        self.system.neogeo_card().inserted()
    }

    /// Whether the memory card's physical write-protect switch is engaged.
    #[must_use]
    pub fn card_write_protected(&self) -> bool {
        self.system.neogeo_card().write_protected()
    }

    /// Whether this session's board fits a physical memory-card slot.
    #[must_use]
    pub fn has_card_slot(&self) -> bool {
        match self.system.neogeo_variant() {
            Some(variant) => variant.has_card_slot(),
            None => true,
        }
    }

    /// Construct a session around an already-booted `System<NeoGeo>` with
    /// default stock settings and no durable store.
    #[must_use]
    pub fn from_neogeo_system(system: System<NeoGeo>) -> Self {
        let board = system.neogeo_board();
        let settings = ResolvedNeoGeoSettings::new(board, NeoGeoFirmwareClass::Stock);
        Self::build(system, None, None, None, settings)
    }

    /// Construct a session around an already-booted `System<NeoGeo>` with
    /// explicit resolved settings and optional persistence from [`crate::neogeo_open_saves`].
    #[must_use]
    pub fn from_neogeo_system_with_saves(
        system: System<NeoGeo>,
        saves: Option<NeoGeoSaves>,
        bios_change: Option<BiosChangeNotice>,
        rtc_seed: Option<RtcSeed>,
        settings: ResolvedNeoGeoSettings,
    ) -> Self {
        Self::build(system, saves, bios_change, rtc_seed, settings)
    }

    fn build(
        system: System<NeoGeo>,
        saves: Option<NeoGeoSaves>,
        bios_change: Option<BiosChangeNotice>,
        rtc_seed: Option<RtcSeed>,
        mut settings: ResolvedNeoGeoSettings,
    ) -> Self {
        let board = system.neogeo_board();
        let pal = system.neogeo_tv_standard() == TvStandard::Pal;
        // ADR-0021 qualifies the board and BIOS together. Until the AES-PAL
        // row is qualified (#975), record the same refusal class for replay
        // and claim admission. Keep Universe and diagnostic reasons distinct.
        if pal && settings.firmware_class == NeoGeoFirmwareClass::Stock {
            settings.firmware_class = NeoGeoFirmwareClass::Unqualified;
        }
        let (machine, behaviour_epoch, schema) = system.neogeo_state_identity();
        let (option_categories, option_defs) = settings.option_schema();
        let board_label = match board {
            Board::Mvs => "Neo Geo MVS",
            Board::Aes if pal => "Neo Geo AES-PAL",
            Board::Aes => "Neo Geo AES",
        };
        let identity = NeoGeoReplayIdentity {
            machine,
            behaviour_epoch,
            schema,
            board,
            firmware_digests: system.neogeo_firmware_digests(),
            cabinet_seal: system.neogeo_cabinet_seal(),
            card_seal: system.neogeo_card_seal(),
            rtc_seed,
            firmware_class: settings.firmware_class,
        };
        Self {
            states: Box::new(state::States::new(&system)),
            recovery: Box::new(system.slot()),
            endpoint: None,
            debug: NeoDebugger::default(),
            prediction: None,
            run_ahead: None,
            picture: Picture::new(WIDTH, if pal { PAL_HEIGHT } else { HEIGHT }),
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(crate::system::PCM),
                complete: true,
            },
            profiling: None,
            digests: None,
            saves,
            bios_change,
            save_anchor: 0,
            confirmable: None,
            speculative: false,
            movie: None,
            cheats: top_cheats::Patches::default(),
            cheats_active: false,
            patched_rom: false,
            identity,
            settings,
            option_categories,
            option_defs,
            integrity_claim: None,
            cold_boot_invalidated: false,
            claim_ended_reason: None,
            info: CoreInfo {
                name: format!("TopEmu · {board_label}"),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec![board_label.into()],
                content_types: vec!["cartridge".into()],
            },
            caps: SessionCaps {
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            ports: controller_ports(system.neogeo_controller()),
            jamma: false,
            start_select: 0,
            extra_starts: 0,
            pad_pressed: [0; 4],
            mahjong_rows: [0; 3],
            dial_prev: [None; 2],
            system,
        }
    }

    #[must_use]
    pub fn board(&self) -> Board {
        self.system.neogeo_board()
    }

    /// Broadcast timing standard of the running machine (`top-lspc` §9.7).
    #[must_use]
    pub fn tv_standard(&self) -> TvStandard {
        self.system.neogeo_tv_standard()
    }

    /// Ticks per field for the running machine's board and timing standard.
    #[must_use]
    pub fn field_ticks(&self) -> u64 {
        self.system.neogeo_field_ticks()
    }

    /// Exact reduced rational field rate `(numerator, denominator)` in fields/s.
    #[must_use]
    pub fn field_rate(&self) -> (u32, u32) {
        self.system.neogeo_field_rate()
    }

    #[must_use]
    pub fn controller(&self) -> ControllerKind {
        self.system.neogeo_controller()
    }

    /// Board oscillator and device clocks. Use [`Self::field_ticks`] and
    /// [`Self::field_rate`] for the active video standard.
    #[must_use]
    pub fn grid(&self) -> NeoGeoTimebase {
        self.system.neogeo_grid()
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    /// # Panics
    /// Panics if the board grid has a zero tick rate.
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.grid().ticks_per_second()).expect("nonzero Neo Geo tick rate")
    }

    #[must_use]
    pub const fn resolved_settings(&self) -> &ResolvedNeoGeoSettings {
        &self.settings
    }

    #[must_use]
    pub const fn replay_identity(&self) -> &NeoGeoReplayIdentity {
        &self.identity
    }

    #[must_use]
    pub const fn rtc_seed(&self) -> Option<&RtcSeed> {
        self.identity.rtc_seed.as_ref()
    }

    /// The clock of the cabinet, for the player. `None` on a board without one.
    #[must_use]
    pub fn clock_reading(&self) -> Option<ClockReading> {
        let now = self.system.neogeo_rtc()?.calendar();
        let time = [now.hour, now.minute, now.second];
        Some(ClockReading {
            path: DevicePath::CONSOLE,
            origin: self.saves.as_ref().and_then(NeoGeoSaves::clock_origin),
            value: ClockValue::date(full_year(now.year), now.month, now.day, time),
        })
    }

    #[must_use]
    pub const fn bios_change(&self) -> Option<&BiosChangeNotice> {
        self.bios_change.as_ref()
    }

    #[must_use]
    pub const fn saves(&self) -> Option<&NeoGeoSaves> {
        self.saves.as_ref()
    }

    pub fn saves_mut(&mut self) -> Option<&mut NeoGeoSaves> {
        self.saves.as_mut()
    }

    /// The host's time in seconds since the Unix epoch, for the stamp of the next
    /// saves. A host that never calls this saves no clock. Call it at the start
    /// too, and before each field.
    pub fn set_save_anchor(&mut self, anchor: u64) {
        if self.save_anchor == 0
            && let Some(saves) = &mut self.saves
        {
            // An entered date runs beside the host's from here.
            saves.follow_clock(&self.system, anchor);
        }
        self.save_anchor = anchor;
    }

    #[must_use]
    pub const fn saves_detached(&self) -> bool {
        match &self.saves {
            Some(saves) => saves.detached(),
            None => false,
        }
    }

    /// Permanently detach every durable key in this session to private working copies.
    pub fn detach_saves(&mut self) {
        if let Some(saves) = &mut self.saves {
            saves.detach();
        }
    }

    /// Surface any pending persistence detach/refusal notification as a host effect.
    pub fn take_save_notice(&mut self) -> Option<Effect> {
        let notice = self.saves.as_mut()?.take_notice()?;
        let text = match notice {
            Notice::Detached => {
                "Saves are private to this session. Progress is kept in savestates. Reopen the console to resume shared saves."
            }
            Notice::Refused => {
                "The save store was corrupt and left untouched. Saves are private to this session."
            }
        };
        Some(Effect {
            time: self.cut(),
            source: SourceId(0),
            ordinal: 0,
            kind: EffectKind::Message(Message {
                text: text.into(),
                duration_ms: 6_000,
                priority: 1,
                level: MessageLevel::Warn,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        })
    }

    /// Confirm the current completed, retained cut into [`NeoGeoSaves`].
    pub fn confirm_saves(&mut self) -> Option<Confirm> {
        if self.saves_detached() || self.confirmable != Some(self.cut()) || self.speculative {
            return None;
        }
        let system = &self.system;
        let anchor = self.save_anchor;
        let saves = self.saves.as_mut()?;
        Some(saves.confirm(system, anchor))
    }

    /// Replace any queued future images with the restored cut after a rewind.
    pub(crate) fn confirm_restored_saves(&mut self) {
        if let Some(saves) = &mut self.saves {
            saves.confirm_restored(&self.system, self.save_anchor);
        }
    }

    /// Offer the next confirmed persistence job (or in-flight retry) to the host.
    pub fn save_write(&mut self) -> Option<&crate::neogeo_persist::Job> {
        if self.saves_detached() {
            return None;
        }
        self.saves.as_mut()?.offer()
    }

    /// Acknowledge a persistence job offered by [`Self::save_write`].
    pub fn acknowledge_save(&mut self, id: u64, outcome: Outcome) -> bool {
        self.saves
            .as_mut()
            .is_some_and(|saves| saves.acknowledge(id, outcome))
    }

    /// Insert or replace a memory card via [`NeoGeoSaves`] at `at`.
    ///
    /// # Errors
    /// Reports a rejected timestamp or an invalid sealed card member.
    pub fn insert_card_at(
        &mut self,
        at: Time,
        card_id: crate::neogeo_persist::CardId,
        loaded_sealed: Option<&[u8]>,
        expected_head: u64,
        default_write_protected: bool,
    ) -> Result<Result<(), crate::NeoGeoOpenError>, SubmitError> {
        let saves = self.saves.as_mut().ok_or(SubmitError::Invalid)?;
        let result = saves.insert_card_at(
            &mut self.system,
            at,
            card_id,
            loaded_sealed,
            expected_head,
            default_write_protected,
        )?;
        // The card image changes immediately, even for a future input edge.
        if result.is_ok() {
            self.debug.reset_cycles();
        }
        Ok(result)
    }

    /// Eject the currently active card via [`NeoGeoSaves`] at `at`.
    ///
    /// # Errors
    /// Reports a rejected timestamp.
    pub fn eject_card(
        &mut self,
        at: Time,
    ) -> Result<Option<crate::neogeo_persist::CardId>, SubmitError> {
        let saves = self.saves.as_mut().ok_or(SubmitError::Invalid)?;
        saves.eject_card(&mut self.system, at)
    }

    /// Change the active card's physical write-protect switch at `at`.
    ///
    /// # Errors
    /// Reports a rejected timestamp.
    pub fn set_card_write_protect(
        &mut self,
        at: Time,
        write_protected: bool,
    ) -> Result<(), SubmitError> {
        if let Some(saves) = &mut self.saves {
            saves.set_card_write_protect(&mut self.system, at, write_protected)
        } else {
            self.system
                .submit_neogeo(at, Input::CardWriteProtect(write_protected))
        }
    }

    /// Export the live 2,048-byte memory-card image.
    #[must_use]
    pub fn export_card(&self) -> [u8; MEMCARD_BYTES] {
        NeoGeoSaves::export_card(&self.system)
    }

    /// Read-only view of the 64 KiB MVS battery-backed RAM (`None` on AES).
    #[must_use]
    pub fn backup_ram(&self) -> Option<&[u8]> {
        self.system.neogeo_backup()
    }

    /// Read-only view of the live 2,048-byte JEIDA memory card image.
    #[must_use]
    pub fn card_bytes(&self) -> &[u8] {
        self.system.neogeo_card_bytes()
    }

    /// Replace the live memory-card bytes from a libretro `SAVE_RAM` mirror
    /// (matching `NgcdSession::import_libretro_card`). Ignored while an
    /// integrity claim is active, on boards without a card slot, or after a
    /// foreign restore or store conflict detached persistence.
    pub fn import_libretro_card(&mut self, bytes: &[u8; MEMCARD_BYTES]) {
        if self.integrity_claim.is_some() || !self.has_card_slot() {
            return;
        }
        if !self.saves_detached() && self.system.neogeo_card_bytes() != bytes {
            let write_protected = self.system.neogeo_card().write_protected();
            self.system.neogeo_replace_card(bytes, write_protected);
            self.debug.reset_cycles();
            if self.cut().edge != 0 {
                self.cold_boot_invalidated = true;
            }
        }
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.integrity_claim
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.integrity_claim.is_some()
    }

    #[must_use]
    pub const fn claim_ended_reason(&self) -> Option<&'static str> {
        self.claim_ended_reason
    }

    /// Single session gate (plan D10, ADR-0005).
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] while any integrity claim is active.
    pub(crate) const fn admit_debug(&self) -> Result<(), DebugError> {
        NeoDebugger::admit(self.integrity_claim.is_some())
    }

    /// Delegate to [`Self::enter_integrity_claim`] with
    /// [`IntegrityClaim::Hardcore`] or [`Self::leave_integrity_claim`].
    ///
    /// # Errors
    /// Same as [`Self::enter_integrity_claim`].
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.integrity_claim.is_some() {
                return Ok(());
            }
            self.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    /// Admit an ADR-0005 / ADR-0021 integrity claim (`Hardcore`, `Ranked`, or `Verify`).
    ///
    /// # Errors
    /// Refuses Universe/diagnostic/unqualified firmware, enhanced options, active
    /// cheats, user-entered RTC seeds (for Hardcore/Ranked), or a non-cold-boot timeline.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if let Some(reason) = self.settings.claim_refusal_reason() {
            return Err(DebugError::IntegrityOption(reason));
        }
        let entered = self
            .identity
            .rtc_seed
            .is_some_and(|seed| seed.source == ClockSource::Entered);
        if entered && claim != IntegrityClaim::Verify {
            return Err(DebugError::IntegrityOption(USER_RTC_CLAIM_REFUSAL));
        }
        if self.patched_rom || self.cheats_active || !self.cheats.is_empty() {
            return Err(DebugError::IntegrityOption(CHEAT_CLAIM_REFUSAL));
        }
        if self.cold_boot_invalidated || self.cut().edge != 0 {
            return Err(DebugError::IntegrityRequiresColdBoot);
        }
        crate::execution::admit_without_run_ahead(self, claim, |s| &mut s.run_ahead)?;
        self.integrity_claim = Some(claim);
        self.claim_ended_reason = None;
        self.prediction = None;
        self.states.rewind = None;
        self.system.neogeo_clear_hold_68000();
        self.system.neogeo_set_ym2610_preview_mix(StemMask::ALL);
        self.debug.ym2610_mix = top_host_api::Ym2610MixControl::default();
        self.debug.reset();
        Ok(())
    }

    pub fn leave_integrity_claim(&mut self) {
        if self.integrity_claim.take().is_some() {
            self.cold_boot_invalidated = true;
        }
    }

    /// Record through the single session gate that this session booted with
    /// normalized-region IPS/BPS/UPS patches applied (`top-content::neogeo::patches`).
    ///
    /// A patched launch cannot enter an integrity claim and reports
    /// [`EnhancementClass::MachineAltering`] in [`CoreSession::integrity`].
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] while any integrity claim is active.
    pub fn mark_cartridge_patched(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.patched_rom = true;
        self.cheats_active = true;
        self.cold_boot_invalidated = true;
        Ok(())
    }

    /// Whether this session was marked as running a region-patched cartridge.
    #[must_use]
    pub const fn cartridge_patched(&self) -> bool {
        self.patched_rom
    }

    /// Session-gated RAM cheat installation (plan D10, ADR-0021, F-NG-CHEATS).
    ///
    /// Only RAM codes targeting canonical 68000 work RAM (`$100000..=$10FFFF`,
    /// big-endian words) apply. ROM, Game Genie and PAR forms are discarded by
    /// [`top_cheats::Patches::retain_supported`] (static ROM hacks use
    /// IPS/BPS/UPS region patches in `top-content::neogeo::patches`). Enabled
    /// codes are session state only and never change cartridge or savestate
    /// identity; they apply at the start of every field through
    /// [`NeoGeoDebugExt::neogeo_debug_write_memory`].
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] while any integrity claim is active.
    pub fn set_cheats(
        &mut self,
        mut patches: top_cheats::Patches,
    ) -> Result<top_cheats::Support, DebugError> {
        self.admit_debug()?;
        let support = top_cheats::Support {
            rom: false,
            ram: true,
        };
        patches.retain_supported(support);
        if !patches.is_empty() {
            self.cold_boot_invalidated = true;
            // Sticky taint: clearing cheats cannot undo prior outside writes
            // or restore claim eligibility until cold boot (ADR-0005/ADR-0021).
            self.cheats_active = true;
        }
        self.cheats = patches;
        Ok(support)
    }

    /// Apply this field's enabled RAM cheat codes at the current cut through
    /// the admitted debugger write path. Returns `true` when guest RAM changed.
    ///
    /// No-op while an integrity claim is active or when no RAM codes are set.
    pub fn apply_cheats_field(&mut self) -> bool {
        if self.integrity_claim.is_some() {
            return false;
        }
        let changed = apply_cheats(&mut self.system, &self.cheats);
        if changed {
            self.debug.reset_cycles();
        }
        changed
    }

    #[must_use]
    pub const fn cheats(&self) -> &top_cheats::Patches {
        &self.cheats
    }

    /// Queue a native input on this board's grid in acceptance order.
    ///
    /// # Errors
    /// Refuses past or foreign ticks, a full queue, or invalid controls.
    pub fn submit_input(&mut self, at: Time, input: Input) -> Result<(), EventError> {
        self.submit_input_inner(at, input, true)
    }

    fn submit_input_inner(
        &mut self,
        at: Time,
        input: Input,
        record: bool,
    ) -> Result<(), EventError> {
        let cut = self.cut();
        self.system.submit_neogeo(at, input).map_err(event_error)?;
        if record && let Some(movie) = &mut self.movie {
            movie.entries.push(NeoGeoMovieEntry {
                cut,
                at,
                input: MovieInput::Board(input),
            });
        }
        Ok(())
    }

    fn change_clock(&mut self, act: ClockAct, record: bool) -> Result<(), EventError> {
        let cut = self.cut();
        self.system.neogeo_change_clock(act).map_err(event_error)?;
        self.cold_boot_invalidated = true;
        if record && let Some(movie) = &mut self.movie {
            movie.entries.push(NeoGeoMovieEntry {
                cut,
                at: cut,
                input: MovieInput::Clock(act),
            });
        }
        Ok(())
    }

    /// Begin recording a [`NeoGeoMovie`] carrying the `File` checkpoint and
    /// sealed boot inputs (including the MVS RTC seed).
    ///
    /// # Errors
    /// Refuses an active integrity claim or a cut that cannot produce a `File` checkpoint.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.integrity_claim.is_some() {
            return Err(StateError::Refused);
        }
        let mut checkpoint = Buffer(Vec::new());
        self.save_state(StateContext::File, &mut checkpoint)?;
        self.movie = Some(NeoGeoMovie {
            checkpoint: checkpoint.0,
            board: self.board(),
            rtc_seed: self.identity.rtc_seed,
            cabinet_seal: self.identity.cabinet_seal,
            card_seal: self.identity.card_seal,
            entries: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_movie(&mut self) -> Option<NeoGeoMovie> {
        self.movie.take()
    }

    #[must_use]
    pub fn presentation(&self) -> NgcdPresentation<'_> {
        NgcdPresentation {
            digital: self.system.neogeo_video(),
        }
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) {
        if self.integrity_claim.is_some() {
            self.run_ahead = None;
            self.prediction = None;
            return;
        }
        self.run_ahead = depth;
        if depth.is_none() {
            self.prediction = None;
        }
    }

    /// The author's names and source lines for both CPUs (T-NEO-DBG8).
    pub fn symbols(&mut self) -> &mut top_probe::symbols::Symbols {
        self.debug.symbol_revision = self.debug.symbol_revision.saturating_add(1);
        if let Some(log) = &mut self.debug.exec.obs.cart_cdl {
            log.invalidate_pins();
        }
        &mut self.debug.symbols
    }

    /// Install host profiling callbacks outside saved state.
    pub fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.profiling = hooks;
    }

    fn advance_field(&mut self, ctl: RunControl, sink: &mut dyn AudioSink) -> RunOutcome {
        let board = self.board();
        let tv = self.tv_standard();
        let grid = self.grid();
        let field = self.field_ticks();
        let pair = grid.output_pair();
        let cut = self.cut();
        let Some(target) = next_field(board, field, cut) else {
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        let start = target.edge - field;
        let first = start.div_ceil(pair);
        if self.pcm.first != first {
            self.pcm.first = first;
            self.pcm.frames.clear();
            self.pcm.complete = cut.edge == start;
        }
        self.confirmable = None;
        self.speculative |= ctl.phase == ExecutionPhase::Speculative;
        self.digests = None;
        self.picture.info = None;
        self.apply_cheats_field();
        let has_preview = self.system.neogeo_has_preview_mix();
        let mut audio = OutputAudio {
            capture: &mut self.pcm,
            sink: (ctl.audio && !has_preview).then_some(&mut *sink),
        };
        let played = if self.debug.armed() {
            let endpoint = self
                .endpoint
                .get_or_insert_with(|| Box::new(self.system.slot()));
            debug_play(
                &mut self.system,
                &mut self.debug,
                (&mut self.recovery, endpoint),
                target,
                &mut audio,
            )
        } else {
            play(
                &mut self.system,
                &mut self.recovery,
                target,
                &mut audio,
                self.profiling,
            )
        };
        if let Some((first, frames)) = self.system.neogeo_take_preview_audio()
            && ctl.audio
        {
            sink.push(PcmBatch {
                first,
                frames: &frames,
                rate: PCM_RATE,
            });
        }
        // A debugger stop on the field's last edge still finishes the field.
        let mut stop = played.err();
        if let Some(reason) = &mut stop {
            if reason.cut != target || reason.stops.is_empty() || !reason.device_errors.is_empty() {
                return RunOutcome::Stopped(stop.unwrap());
            }
            reason.field_finalized = true;
        }
        let info = field_info(board, tv, field, target);
        let digital = self.system.neogeo_video();
        {
            let _output = self.profiling.map(|hooks| hooks.scope(Stage::NgcdOutput));
            self.digests = self.pcm.digest().map(|aud1| FrameDigests {
                vid2: digital.digest(),
                aud1,
            });
            if ctl.video {
                self.picture.render(digital, info);
            }
        }
        if !self.speculative {
            self.confirmable = Some(target);
        }
        if ctl.phase == ExecutionPhase::Retained {
            self.confirm_saves();
        }
        if ctl.phase == ExecutionPhase::Retained
            && self.integrity_claim.is_none()
            && self.debug.has_freezes()
        {
            let cut = self.cut();
            self.debug.apply_freezes(&mut self.system, cut);
        }
        let boundary = self.debug.field_boundary(&self.system, target, info.index);
        if !boundary.is_empty() {
            let reason = stop.get_or_insert_with(|| stopped(target, target));
            reason.stops.extend(boundary);
            reason.field_finalized = true;
        }
        stop.map_or(RunOutcome::FrameDone, |mut reason| {
            reason.step_pending = self.debug.step_pending();
            RunOutcome::Stopped(reason)
        })
    }

    fn predict(&mut self, depth: NonZeroU8) -> bool {
        let board = self.board();
        let tv = self.tv_standard();
        let field = self.field_ticks();
        let (width, height) = (self.picture.width, self.picture.height);
        let prediction = self.prediction.get_or_insert_with(|| {
            Box::new(Prediction {
                slot: self.system.slot(),
                picture: Picture::new(width, height),
            })
        });
        if self.system.save(&mut prediction.slot).is_err() {
            return false;
        }
        let complete = (0..depth.get()).all(|_| {
            next_field(board, field, self.system.cut()).is_some_and(|target| {
                if self.integrity_claim.is_none() {
                    apply_cheats(&mut self.system, &self.cheats);
                }
                matches!(
                    self.system.run_until(&mut Play, target, &mut self.recovery),
                    top_core::RunOutcome::Reached(cut) if cut == target
                )
            })
        });
        if complete {
            prediction.picture.render(
                self.system.neogeo_video(),
                field_info(board, tv, field, self.system.cut()),
            );
        }
        self.system
            .load(&mut prediction.slot)
            .expect("restore native Neo Geo prediction");
        complete
    }

    pub(crate) fn restored_timeline(&mut self) {
        let board = self.board();
        let tv = self.tv_standard();
        let field = self.field_ticks();
        self.system.neogeo_clear_hold_68000();
        self.debug.loaded();
        self.confirmable = None;
        self.speculative = false;
        self.digests = None;
        if let Some(saves) = &mut self.saves {
            saves.follow_clock(&self.system, self.save_anchor);
        }
        self.pcm.first = u64::MAX;
        self.picture.info = None;
        // Clear session-side diff/delta caches after restore; live guest state
        // in the core reconverges on the next host event.
        self.start_select = 0;
        self.extra_starts = 0;
        self.pad_pressed = [0; 4];
        self.mahjong_rows = [0; 3];
        self.dial_prev = [None; 2];
        if self.slot_ready() {
            self.picture.render(
                self.system.neogeo_video(),
                field_info(board, tv, field, self.cut()),
            );
        }
    }
}

impl CoreSession for NeoGeoSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &self.caps
    }
    fn av_info(&self) -> AvInfo {
        let (num, den) = self.field_rate();
        let height = self.picture.height;
        AvInfo {
            width: self.picture.width,
            height,
            max_width: WIDTH,
            max_height: height,
            aspect: ASPECT,
            fps: ratio(u64::from(num), u64::from(den)),
            sample_rate: PCM_RATE,
        }
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn top_host_api::MediaControl> {
        None
    }
    fn memory(&self) -> &dyn MemoryMap {
        self
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        if self.integrity_mode() {
            None
        } else {
            Some(self)
        }
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    #[allow(clippy::too_many_lines)] // Keep host event dispatch and submission together.
    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let at = ev.at.unwrap_or_else(|| self.cut());
        match ev.kind {
            HostEventKind::Device { path, input } if self.jamma => {
                top_host_api::controls::admit_device(&*self, self.cut(), ev.at, path, &input)?;
                self.jamma_input(at, path, input.actions)
            }
            HostEventKind::Pad { port, buttons } => self.push_player_pad(at, port, buttons),
            HostEventKind::TapPad {
                socket, buttons, ..
            } => {
                if self.controller() != ControllerKind::Kizuna4p || socket >= 4 {
                    return Err(EventError::Unsupported);
                }
                self.push_player_pad(at, u32::from(socket), buttons)
            }
            HostEventKind::NeoGeoMahjong { rows } => {
                if self.controller() != ControllerKind::Mahjong {
                    return Err(EventError::Unsupported);
                }
                for (row, raw) in rows.into_iter().enumerate() {
                    let mask = if row == 2 { 0x1f } else { 0x7f };
                    let next = raw & mask;
                    if next != self.mahjong_rows[row] {
                        self.mahjong_rows[row] = next;
                        self.submit_input(
                            at,
                            Input::MahjongRow {
                                row: u8::try_from(row).expect("row < 3"),
                                pressed: next,
                            },
                        )?;
                    }
                }
                Ok(())
            }
            HostEventKind::Trackball { port, input } => match self.controller() {
                ControllerKind::IrrMaze if port == 0 => {
                    let dx = wrap_delta_i8(i32::from(input.delta[0]));
                    let dy = wrap_delta_i8(i32::from(input.delta[1]));
                    if dx != 0 {
                        self.submit_input(at, Input::TrackballDelta { axis: 0, delta: dx })?;
                    }
                    if dy != 0 {
                        self.submit_input(at, Input::TrackballDelta { axis: 1, delta: dy })?;
                    }
                    self.submit_input(at, Input::TrackballButtons(input.buttons & 0x0f))
                }
                ControllerKind::PopBounceDial if port < 2 => {
                    let p = u8::try_from(port).expect("port < 2");
                    let delta = wrap_delta_i8(i32::from(input.delta[0]));
                    if delta != 0 {
                        self.submit_input(at, Input::DialDelta { port: p, delta })?;
                    }
                    let pressed = (self.pad_pressed[usize::from(p)] & !0x10)
                        | if input.buttons & 1 != 0 { 0x10 } else { 0 };
                    if pressed != self.pad_pressed[usize::from(p)] {
                        self.pad_pressed[usize::from(p)] = pressed;
                        self.submit_input(at, Input::Pad { port: p, pressed })?;
                    }
                    Ok(())
                }
                _ => Err(EventError::Unsupported),
            },
            HostEventKind::Mouse {
                port,
                dx,
                dy,
                buttons,
            } if self.controller() == ControllerKind::IrrMaze && port == 0 => {
                // `HostEventKind::Mouse` uses +Y up; convert back to screen-down delta.
                let dx = wrap_delta_i8(dx);
                let dy = wrap_delta_i8(dy.wrapping_neg());
                if dx != 0 {
                    self.submit_input(at, Input::TrackballDelta { axis: 0, delta: dx })?;
                }
                if dy != 0 {
                    self.submit_input(at, Input::TrackballDelta { axis: 1, delta: dy })?;
                }
                self.submit_input(at, Input::TrackballButtons(buttons & 0x0f))
            }
            HostEventKind::Paddle {
                port,
                position,
                fire,
            } if self.controller() == ControllerKind::PopBounceDial && port < 2 => {
                let idx = usize::from(u8::try_from(port).expect("port < 2"));
                let prev = self.dial_prev[idx].replace(position).unwrap_or(position);
                let delta = i8::from_le_bytes([position.wrapping_sub(prev)]);
                if delta != 0 {
                    self.submit_input(
                        at,
                        Input::DialDelta {
                            port: u8::try_from(idx).expect("idx < 2"),
                            delta,
                        },
                    )?;
                }
                let pressed = (self.pad_pressed[idx] & !0x10) | if fire { 0x10 } else { 0 };
                if pressed != self.pad_pressed[idx] {
                    self.pad_pressed[idx] = pressed;
                    self.submit_input(
                        at,
                        Input::Pad {
                            port: u8::try_from(idx).expect("idx < 2"),
                            pressed,
                        },
                    )?;
                }
                Ok(())
            }
            HostEventKind::Option { key, value } if key == NEOGEO_RUN_AHEAD_KEY => {
                let depth = match value.as_str() {
                    "0" => None,
                    "1" => NonZeroU8::new(1),
                    "2" => NonZeroU8::new(2),
                    _ => return Err(EventError::Unsupported),
                };
                if depth.is_some() && self.integrity_claim.is_some() {
                    return Err(EventError::Refused);
                }
                self.set_run_ahead(depth);
                Ok(())
            }
            HostEventKind::Option { key, value } if key == NEOGEO_DIP_FREE_PLAY_KEY => {
                self.set_live_dip_bit(6, value == "on")
            }
            HostEventKind::Option { key, value } if key == NEOGEO_DIP_FREEZE_KEY => {
                self.set_live_dip_bit(7, value == "on")
            }
            HostEventKind::Option { key, .. } if key == NEOGEO_CROP_304_KEY => Ok(()),
            HostEventKind::Reset(ResetKind::Soft) => self.submit_input(at, Input::Reset),
            HostEventKind::Clock { path, act } => {
                admit_path(self.cut(), ev.at, path)?;
                if self.integrity_claim.is_some() {
                    return Err(EventError::Refused);
                }
                if path != DevicePath::CONSOLE {
                    return Err(EventError::Unsupported);
                }
                self.change_clock(act, true)
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let result = self.advance_field(ctl, out.audio);
        let retained = result == RunOutcome::FrameDone && ctl.phase == ExecutionPhase::Retained;
        if retained && let Some(notice) = self.take_save_notice() {
            out.effects.stage(notice);
        }
        let prediction = ctl.video
            && retained
            && self.integrity_claim.is_none()
            && self.run_ahead.is_some_and(|depth| self.predict(depth));
        let frame = if prediction {
            self.prediction
                .as_ref()
                .and_then(|prediction| prediction.picture.frame())
        } else {
            self.retained_picture()
        };
        out.video = frame.map_or(VideoOut::None, VideoOut::Software);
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
        let mut options = vec![
            (
                "neogeo_board".into(),
                match self.board() {
                    Board::Mvs => "mvs",
                    Board::Aes if self.tv_standard() == TvStandard::Pal => "aes-pal",
                    Board::Aes => "aes",
                }
                .into(),
            ),
            (
                "neogeo_firmware_class".into(),
                self.settings.firmware_class.as_str().into(),
            ),
            (NEOGEO_CONTROLLER_KEY.into(), self.controller().key().into()),
        ];
        if let Some(seed) = self.identity.rtc_seed {
            let source = match seed.source {
                ClockSource::Host => "host",
                ClockSource::Fixed => "fixed",
                ClockSource::Entered => "entered",
            };
            options.push((NEOGEO_RTC_KEY.into(), source.into()));
        }
        if self.patched_rom {
            options.push(("neogeo_patched_rom".into(), "true".into()));
        }
        let mut enhancements = Vec::new();
        if self.settings.enhanced_options || self.cheats_active || !self.cheats.is_empty() {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        IntegrityReport {
            options,
            hacks: Vec::new(),
            enhancements,
        }
    }
}

impl OptionSet for NeoGeoSession {
    fn categories(&self) -> &[OptionCategory] {
        &self.option_categories
    }
    fn schema(&self) -> &[OptionDef] {
        &self.option_defs
    }
    fn value(&self, key: &str) -> Option<&str> {
        match key {
            NEOGEO_RUN_AHEAD_KEY => Some(match self.run_ahead.map(NonZeroU8::get) {
                Some(1) => "1",
                Some(2) => "2",
                _ => "0",
            }),
            _ => None,
        }
    }
}

impl PortSet for NeoGeoSession {
    fn controls(
        &self,
        path: top_host_api::DevicePath,
    ) -> Option<&'static top_host_api::DeviceControls> {
        self.jamma
            .then(|| crate::arcade::devices::controls(path))
            .flatten()
    }

    fn devices(&self, port: u32) -> &[PortDevice] {
        match port {
            0 => &self.ports[0],
            1 => &self.ports[1],
            _ => &[],
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        match port {
            0 => Some(self.ports[0][0].id),
            1 => Some(self.ports[1][0].id),
            _ => None,
        }
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl MemoryMap for NeoGeoSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const CARD: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"CARD")),
            start: 0,
            len: MEMCARD_BYTES as u64,
            read_only: true,
            big_endian: false,
        };
        &[CARD]
    }
    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then(|| self.system.neogeo_card_bytes())
    }
}

struct Prediction {
    slot: Slot<NeoGeoMachine>,
    picture: Picture,
}

struct Picture {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
    info: Option<FieldInfo>,
}

impl Picture {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0; 4]; (width * height) as usize],
            info: None,
        }
    }

    fn render(&mut self, digital: top_core::neogeo::Surface<'_>, info: FieldInfo) {
        for (dst, pixel) in self
            .pixels
            .iter_mut()
            .zip((NgcdPresentation { digital }).colors())
        {
            *dst = pixel.to_ne_bytes();
        }
        self.info = Some(info);
    }

    fn frame(&self) -> Option<FrameRef<'_>> {
        Some(FrameRef {
            pixels: self.pixels.as_flattened(),
            width: self.width,
            height: self.height,
            pitch: self.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: Some(self.info.as_ref()?),
        })
    }
}

fn next_field(board: Board, field: u64, cut: Time) -> Option<Time> {
    (cut.edge / field + 1)
        .checked_mul(field)
        .map(|edge| board_time(board, edge))
}

const fn field_info(board: Board, tv: TvStandard, field: u64, end: Time) -> FieldInfo {
    let standard = match tv {
        TvStandard::Ntsc => VideoStandard::Ntsc,
        TvStandard::Pal => VideoStandard::Pal,
    };
    FieldInfo {
        index: end.edge / field - 1,
        start: board_time(board, end.edge - field),
        end,
        parity: Parity::Progressive,
        aligned: true,
        start_cut: None,
        complete: true,
        standard,
        aperture: Aperture::FullRaster,
    }
}

fn play(
    system: &mut System<NeoGeo>,
    recovery: &mut Slot<NeoGeoMachine>,
    target: Time,
    audio: &mut impl av::AudioSink,
    profiling: Option<Callbacks>,
) -> Result<(), StopReason> {
    let outcome = if let Some(hooks) = profiling {
        let _core = hooks.scope(Stage::Scheduler);
        if let Some(callbacks) = hooks.sampling {
            let state = SampleState::new(callbacks);
            let outcome = system.run_neogeo_with_audio(
                &mut ProfiledPlay(state.hooks()),
                target,
                recovery,
                audio,
            );
            state.finish();
            outcome
        } else {
            system.run_neogeo_with_audio(&mut ProfiledPlay(hooks), target, recovery, audio)
        }
    } else {
        system.run_neogeo_with_audio(&mut Play, target, recovery, audio)
    };
    settle(system, target, outcome)
}

/// Run to `target` on the stoppable path while a rule, step, or observer is armed.
fn debug_play(
    system: &mut System<NeoGeo>,
    debug: &mut NeoDebugger,
    (recovery, endpoint): (&mut Slot<NeoGeoMachine>, &mut Slot<NeoGeoMachine>),
    target: Time,
    audio: &mut impl av::AudioSink,
) -> Result<(), StopReason> {
    use top_core::RunOutcome::{DeviceStopped, MediaFault, Reached, Stopped};
    debug.observe_from(system, system.cut());
    debug
        .exec
        .obs
        .cart
        .get_or_insert_with(|| Box::new(mapping::Capture::new(system)));
    if let Some(cycles) = &mut debug.exec.obs.cycles {
        cycles.begin(system);
    }
    debug.exec.stopping = true;
    let outcome =
        system.run_neogeo_stoppable_with_audio(&mut debug.exec, target, recovery, endpoint, audio);
    let retained = matches!(
        outcome,
        Reached(_) | Stopped { .. } | DeviceStopped { .. } | MediaFault { .. }
    );
    if let Some(log) = &mut debug.exec.obs.cart_cdl {
        log.finish(system.cut(), retained);
    }
    debug.finish_run(system, system.cut(), retained);
    let (mut reason, stops) = match outcome {
        Stopped { cut, stops } => (stopped(cut, target), stops),
        DeviceStopped { cut, errors, stops } => {
            (crate::md::device_stop(cut, target, errors), stops)
        }
        other => return settle(system, target, other),
    };
    debug.project(system, stops, &mut reason);
    Err(reason)
}

fn settle<R>(
    system: &System<NeoGeo>,
    target: Time,
    outcome: top_core::RunOutcome<R>,
) -> Result<(), StopReason> {
    use top_core::RunOutcome::{DeviceStopped, MediaFault, Reached, UnknownHardware};
    let stop = match outcome {
        Reached(cut) if cut == target => return Ok(()),
        DeviceStopped { cut, errors, .. } => crate::md::device_stop(cut, target, errors),
        MediaFault { cut, fault } => StopReason {
            device_errors: vec![DeviceFault {
                source: SourceId::MEDIA,
                code: fault.code,
                diagnostics: vec![Diagnostic::Media {
                    frame: fault.frame,
                    container: fault.container,
                    path: fault.path,
                    reason: fault.reason,
                }],
            }],
            ..stopped(cut, target)
        },
        UnknownHardware { cut, evidence } => StopReason {
            device_errors: vec![DeviceFault {
                source: SourceId(0),
                code: 0,
                diagnostics: vec![Diagnostic::Evidence(evidence)],
            }],
            ..stopped(cut, target)
        },
        _ => stopped(system.cut(), target),
    };
    Err(stop)
}

struct OutputAudio<'a> {
    capture: &'a mut Pcm,
    sink: Option<&'a mut dyn AudioSink>,
}

impl av::AudioSink for OutputAudio<'_> {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        if let Some(sink) = &mut self.sink {
            sink.push(PcmBatch {
                first: batch.first,
                frames: batch.frames,
                rate: PCM_RATE,
            });
        }
        self.capture.push(batch);
    }
}

const fn event_error(error: SubmitError) -> EventError {
    match error {
        SubmitError::Past => EventError::Past,
        SubmitError::Full => EventError::Full,
        SubmitError::Invalid => EventError::Unsupported,
    }
}

/// Write one field of RAM cheat codes into canonical 68000 work RAM
/// (`$100000..=$10FFFF`, big-endian words) through the admitted debugger write
/// path. Each patch is submitted separately so a later code at the same
/// address overrides an earlier one instead of tripping duplicate-target
/// validation.
fn apply_cheats(system: &mut System<NeoGeo>, patches: &top_cheats::Patches) -> bool {
    if patches.ram_is_empty() {
        return false;
    }
    let mut changed = false;
    for patch in patches.ram_writes() {
        if top_cheats::validate(top_cheats::System::NeoGeo, *patch).is_err() {
            continue;
        }
        let (address, bytes) = match *patch {
            top_cheats::Patch::RamByte { address, value } => (address, vec![value]),
            top_cheats::Patch::RamWord { address, value } => {
                (address, value.to_be_bytes().to_vec())
            }
            top_cheats::Patch::RomWord { .. } | top_cheats::Patch::RomByte { .. } => {
                // Unreachable via `ram_writes()`, kept as defence against future kinds.
                continue;
            }
        };
        let write = NeoGeoMemoryWrite {
            space: NeoGeoWriteSpace::Main,
            address: u64::from(address),
            bytes,
        };
        if let Ok(changes) = system.neogeo_debug_write_memory(&[write]) {
            changed |= !changes.is_empty();
        }
    }
    changed
}

impl NeoGeoSession {
    /// Use the shared Arcade controls only for an explicitly selected MVS cabinet.
    pub fn enable_jamma(&mut self) {
        self.jamma = self.board() == Board::Mvs && self.controller() == ControllerKind::Standard;
    }

    fn jamma_input(
        &mut self,
        at: Time,
        path: top_host_api::DevicePath,
        actions: u32,
    ) -> Result<(), EventError> {
        if path == top_host_api::DevicePath::CONSOLE {
            let [switches, starts, ..] = actions.to_le_bytes();
            self.start_select = (starts & 1) | ((starts & 2) << 1);
            self.submit_input(at, Input::Coins(switches & 15))?;
            self.submit_input(at, Input::Service(switches & 0x30 != 0))?;
            self.submit_input(at, Input::Test(switches & 0x40 != 0))?;
            self.submit_input(at, Input::StartSelect(self.start_select))
        } else {
            let port = u8::try_from(path.port).map_err(|_| EventError::Unsupported)?;
            let pressed = actions.to_le_bytes()[0];
            self.pad_pressed[usize::from(port)] = pressed;
            self.submit_input(at, Input::Pad { port, pressed })
        }
    }

    fn push_player_pad(&mut self, at: Time, port: u32, buttons: u16) -> Result<(), EventError> {
        let port = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
        let (pressed, ss) = pad_bits(buttons);
        match port {
            0 | 1 => {
                self.pad_pressed[usize::from(port)] = pressed;
                let shift = port * 2;
                let mask = 0x03u8 << shift;
                self.start_select = (self.start_select & !mask) | ((ss & 0x03) << shift);
                self.submit_input(at, Input::Pad { port, pressed })?;
                self.submit_input(at, Input::StartSelect(self.start_select))
            }
            2 | 3 if self.controller() == ControllerKind::Kizuna4p => {
                self.pad_pressed[usize::from(port)] = pressed;
                let bit = 1u8 << (port - 2);
                self.extra_starts = (self.extra_starts & !bit) | if ss & 1 != 0 { bit } else { 0 };
                self.submit_input(at, Input::Pad { port, pressed })?;
                self.submit_input(at, Input::ExtraStarts(self.extra_starts))
            }
            _ => Err(EventError::Unsupported),
        }
    }
}

fn controller_ports(kind: ControllerKind) -> [[PortDevice; 1]; 2] {
    let joy = PortDevice {
        id: NEOGEO_JOYPAD,
        label: "Neo Geo Pad".into(),
    };
    match kind {
        ControllerKind::Standard => [[joy.clone()], [joy]],
        ControllerKind::Mahjong => [
            [PortDevice {
                id: NEOGEO_MAHJONG,
                label: "Mahjong panel".into(),
            }],
            [joy],
        ],
        ControllerKind::IrrMaze => [
            [PortDevice {
                id: NEOGEO_IRRMAZE_TRACKBALL,
                label: "Irritating Maze trackball".into(),
            }],
            [joy],
        ],
        ControllerKind::Kizuna4p => [
            [PortDevice {
                id: NEOGEO_KIZUNA_4P,
                label: "Kizuna 4P adapter".into(),
            }],
            [PortDevice {
                id: NEOGEO_KIZUNA_4P,
                label: "Kizuna 4P adapter".into(),
            }],
        ],
        ControllerKind::PopBounceDial => [
            [PortDevice {
                id: NEOGEO_POPBOUNCE_DIAL,
                label: "Pop 'n Bounce dial".into(),
            }],
            [PortDevice {
                id: NEOGEO_POPBOUNCE_DIAL,
                label: "Pop 'n Bounce dial".into(),
            }],
        ],
    }
}

const fn wrap_delta_i8(delta: i32) -> i8 {
    i8::from_le_bytes([delta.to_le_bytes()[0]])
}

/// The Neo Geo levels of a host pad: Up, Down, Left, Right, A, B, C and D from
/// bit 0, then Start and Select from bit 0.
#[must_use]
pub fn pad_bits(buttons: u16) -> (u8, u8) {
    // RETRO_DEVICE_ID_JOYPAD order, mapped by button label (matches NGCD).
    let mut pressed = 0;
    for (wire, id) in [4, 5, 6, 7, 8, 0, 1, 9].into_iter().enumerate() {
        pressed |= (u8::from(buttons & (1 << id) != 0)) << wire;
    }
    (
        pressed,
        u8::from(buttons & 8 != 0) | (u8::from(buttons & 4 != 0) << 1),
    )
}

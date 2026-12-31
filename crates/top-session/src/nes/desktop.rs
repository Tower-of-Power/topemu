// SPDX-License-Identifier: MPL-2.0
//! Desktop `CoreSession`, `OptionSet`, `PortSet`, `MemoryMap`, live
//! presentation/configuration controls, and ADR-0005 integrity gate for
//! [`NesSession`] (ADR-0005, ADR-0029 §§1.2, 5.1, 7, 9).

use alloc::{boxed::Box, string::String, sync::Arc, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};

use top_core::nes::prelude::*;
use top_core::{
    System,
    av::{
        Aperture, FieldInfo as CoreFieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId,
        SourceLine, SourceSpan, VideoStandard,
    },
    cartridge::nes::{
        container::{Console, HardwareFields, Timing},
        loader::{self, Load, LoadError, ResolvedCartridge},
    },
    nes::{
        ExpansionAudioRouting, Nes, NesBootMedia, NesConfig, NesConsoleProfile, NesExpansionDevice,
        NesFaultProbe, NesHostEvent, NesPortDevice, NesPowerOnError, NesTapeImage,
        NesVideoMetadata, NromPrgRamPolicy, PowerOnRamPattern, PpuRevision, VAUS_MAX_POS,
        VAUS_MIN_POS, ZAPPER_APERTURE_HEIGHT, ZAPPER_APERTURE_WIDTH, ZapperTrigger,
    },
    profile::{Callbacks, Hooks as _, Stage},
    sms::ShutterEye,
};
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, DebugError, EnhancementClass,
    EventError, ExecutionPhase, FieldInfo, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, OptionCategory,
    OptionDef, OptionSet, OptionValue, PcmBatch, PixelFormat, PortDevice, PortSet, Probe, Ratio,
    ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink,
    StateSource, StateToken, StopReason, Time, VideoOut,
};

use super::{NesOutput, NesSession, StoredPicture};
use crate::{
    HostedRewindPicture, IntegrityClaim,
    nes_video::{
        NES_ACTIVE_HEIGHT, NES_ACTIVE_WIDTH, NesAspectMode, NesCustomPalette, NesOverscanCrop,
        NesPalError, NesPalette, NesPresentationSettings, NesPresenter, NtscFilter,
    },
    system::stopped,
    video::stereo::{Anaglyph, EyeHistory, EyeOrder, Stereo},
};

/// Console timing / TV standard override (`auto`, `ntsc`, `pal`, `dendy`).
pub const NES_REGION_KEY: &str = "nes.region";
/// Physical console profile override (`auto`, `nes-001`, `nes-101`, `famicom`,
/// `av-famicom`, `pal-nes`, `dendy`).
pub const NES_CONSOLE_KEY: &str = "nes.console";
/// Cold-boot WRAM initialization policy (`zero`, `all-ff`, `alternating`, `seeded`).
pub const NES_POWER_ON_RAM_KEY: &str = "nes.power_on_ram";
/// Presentation palette selection (`auto`, `ntsc-v1`, `pal-v1`, `custom`).
pub const NES_PALETTE_KEY: &str = "nes.palette";
/// Desktop path to a user `.pal` file (192 or 1,536 bytes; loaded by host).
pub const NES_PALETTE_FILE_KEY: &str = "nes.palette_file";
/// Hex-encoded `.pal` bytes delivered live to `NesSession::push_event`.
pub const NES_PALETTE_DATA_KEY: &str = "nes.palette_data";
/// Presentation overscan crop (`ntsc-8` default 8 top/bottom lines, `off`, `all-8`).
pub const NES_OVERSCAN_CROP_KEY: &str = "nes.overscan_crop";
/// Presentation NTSC composite filter toggle (`off`, `composite`).
pub const NES_NTSC_FILTER_KEY: &str = "nes.ntsc_filter";
/// Presentation pixel aspect ratio (`native`, `pal-11-8`, `square`).
pub const NES_ASPECT_KEY: &str = "nes.aspect";
/// Famicom 3D System presentation mode.
pub const NES_3D_KEY: &str = "nes.3d";
/// Run-ahead prediction depth in fields (`0`, `1`, `2`; refused under claims).
pub const NES_RUN_AHEAD_KEY: &str = "nes.run_ahead";
/// Non-stock expansion-audio hardware mod (`off`, `nes001-mod`, `adapter-passthrough`).
pub const NES_EXPANSION_AUDIO_MOD_KEY: &str = "nes.expansion_audio_mod";
/// Shows the sprites past the eighth on a line (`off`, `on`; refused under claims).
pub const NES_SPRITE_LIMIT_KEY: &str = "nes.sprite_limit_removal";
/// Controller port 1 peripheral (`pad`, `zapper`; hot-plugged at frame cut).
pub const NES_PORT1_KEY: &str = "nes.port1";
/// Controller port 2 / Famicom DA-15 peripheral (`pad`, `zapper`; hot-plugged at frame cut).
pub const NES_PORT2_KEY: &str = "nes.port2";
/// Ordered NES controller port option keys (`[Port 1, Port 2]`).
pub const NES_PORT_KEYS: [&str; 2] = [NES_PORT1_KEY, NES_PORT2_KEY];

/// Standard NES / Famicom 8-button controller device ID.
pub const NES_JOYPAD: u32 = 1;
/// NES / Famicom Zapper optical light gun device ID.
pub const NES_ZAPPER: u32 = 2;
/// NES Four Score 4-player adapter occupying `J1+J2` atomically.
pub const NES_FOUR_SCORE: u32 = 3;
/// Famicom DA-15 Hori 4 Players Adapter.
pub const NES_HORI_4P: u32 = 4;
/// NES / Famicom Arkanoid Vaus paddle controller.
pub const NES_VAUS: u32 = 5;
/// NES Power Pad (Side B, printed 1–12).
pub const NES_POWER_PAD_B: u32 = 6;
/// NES Power Pad (Side A, mirrored rows).
pub const NES_POWER_PAD_A: u32 = 7;
/// Famicom DA-15 Family Trainer mat (Side B, printed 1–12).
pub const NES_FAMILY_TRAINER_B: u32 = 8;
/// Famicom DA-15 Family Trainer mat (Side A, mirrored columns).
pub const NES_FAMILY_TRAINER_A: u32 = 9;
/// Passive SNES Mouse adapter (`J1`/`J2` D0 or Famicom DA-15 D1).
pub const NES_SNES_MOUSE: u32 = 10;

const NTSC_FPS: Ratio = ratio(39_375_000, 655_171);
const PAL_FPS: Ratio = ratio(322_445, 6_448);
const NTSC_TICKS_RATIO: Ratio = ratio(472_500_000, 11);
const PAL_TICKS_RATIO: Ratio = ratio(53_203_425, 1);
const NTSC_TICKS_HZ: NonZeroU64 = NonZeroU64::new(42_954_545).unwrap();
const PAL_TICKS_HZ: NonZeroU64 = NonZeroU64::new(53_203_425).unwrap();
const PCM_RATE: Ratio = ratio(48_000, 1);

const MAX_FIELD_LINES: usize = 314;
const MAX_FIELD_SPANS: usize = MAX_FIELD_LINES * 4;
const MAX_FIELD_CODES: usize = MAX_FIELD_LINES * 341;

const CLAIM_EXP_MOD: &str =
    "Non-stock NES expansion-audio routing mod is refused under Hardcore, Ranked, and Verify.";
const CLAIM_NROM_RAM: &str =
    "Non-stock NROM PRG-RAM override is refused under Hardcore, Ranked, and Verify.";
const CLAIM_BOARD_CONFLICT: &str =
    "Conflicting NES board override is refused under Hardcore, Ranked, and Verify.";
const CLAIM_MACHINE_ALTERING: &str =
    "Non-stock NES machine-altering options are refused under Hardcore, Ranked, and Verify.";

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

/// Palette selector controlling built-in `#683` presets vs user `.pal` import.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NesPaletteMode {
    #[default]
    Auto,
    NtscV1,
    PalV1,
    Custom,
}

impl NesPaletteMode {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "ntsc-v1" => Some(Self::NtscV1),
            "pal-v1" => Some(Self::PalV1),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::NtscV1 => "ntsc-v1",
            Self::PalV1 => "pal-v1",
            Self::Custom => "custom",
        }
    }
}

/// Region / TV timing selection (`auto` follows the staged loader).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NesRegionChoice {
    #[default]
    Auto,
    Ntsc,
    Pal,
    Dendy,
}

impl NesRegionChoice {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "ntsc" => Some(Self::Ntsc),
            "pal" => Some(Self::Pal),
            "dendy" => Some(Self::Dendy),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Ntsc => "ntsc",
            Self::Pal => "pal",
            Self::Dendy => "dendy",
        }
    }

    #[must_use]
    pub const fn to_timing(self) -> Option<Timing> {
        match self {
            Self::Auto => None,
            Self::Ntsc => Some(Timing::Ntsc),
            Self::Pal => Some(Timing::Pal),
            Self::Dendy => Some(Timing::Dendy),
        }
    }
}

/// Physical console profile selection (`auto` follows the staged loader).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NesConsoleChoice {
    #[default]
    Auto,
    Nes001,
    Nes101,
    FamicomRf,
    AvFamicom,
    PalNes,
    Dendy,
}

impl NesConsoleChoice {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "nes-001" => Some(Self::Nes001),
            "nes-101" => Some(Self::Nes101),
            "famicom" => Some(Self::FamicomRf),
            "av-famicom" => Some(Self::AvFamicom),
            "pal-nes" => Some(Self::PalNes),
            "dendy" => Some(Self::Dendy),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Nes001 => "nes-001",
            Self::Nes101 => "nes-101",
            Self::FamicomRf => "famicom",
            Self::AvFamicom => "av-famicom",
            Self::PalNes => "pal-nes",
            Self::Dendy => "dendy",
        }
    }

    #[must_use]
    pub const fn profile(self) -> Option<NesConsoleProfile> {
        match self {
            Self::Auto => None,
            Self::Nes001 => Some(NesConsoleProfile::Nes001),
            Self::Nes101 => Some(NesConsoleProfile::Nes101),
            Self::FamicomRf => Some(NesConsoleProfile::FamicomRf),
            Self::AvFamicom => Some(NesConsoleProfile::AvFamicom),
            Self::PalNes => Some(NesConsoleProfile::PalNes),
            Self::Dendy => Some(NesConsoleProfile::Dendy),
        }
    }
}

/// Overscan crop preset key.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NesCropPreset {
    /// 8 lines top and bottom (`256×224`, default per issue `#690` / ADR-0029 §5.1).
    #[default]
    Ntsc8,
    /// Full `256×240` active PPU aperture.
    Off,
    /// 8 pixels on all four sides (`240×224`).
    All8,
}

impl NesCropPreset {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ntsc-8" => Some(Self::Ntsc8),
            "off" => Some(Self::Off),
            "all-8" => Some(Self::All8),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ntsc8 => "ntsc-8",
            Self::Off => "off",
            Self::All8 => "all-8",
        }
    }

    #[must_use]
    pub const fn crop(self) -> NesOverscanCrop {
        match self {
            Self::Ntsc8 => NesOverscanCrop::ntsc_default(),
            Self::Off => NesOverscanCrop::none(),
            Self::All8 => NesOverscanCrop {
                left: 8,
                top: 8,
                right: 8,
                bottom: 8,
            },
        }
    }
}

/// Power-on RAM fill policy key (`S-NES-SYS` §6, `U-1147`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NesPowerOnRamChoice {
    #[default]
    AllZero,
    AllFf,
    Alternating,
    Seeded,
}

impl NesPowerOnRamChoice {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "zero" => Some(Self::AllZero),
            "all-ff" => Some(Self::AllFf),
            "alternating" => Some(Self::Alternating),
            "seeded" => Some(Self::Seeded),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AllZero => "zero",
            Self::AllFf => "all-ff",
            Self::Alternating => "alternating",
            Self::Seeded => "seeded",
        }
    }

    #[must_use]
    pub const fn from_pattern(pattern: PowerOnRamPattern) -> Self {
        match pattern {
            PowerOnRamPattern::AllZero => Self::AllZero,
            PowerOnRamPattern::AllFf => Self::AllFf,
            PowerOnRamPattern::Alternating4Bytes => Self::Alternating,
            PowerOnRamPattern::DeterministicPattern(_) => Self::Seeded,
        }
    }

    #[must_use]
    pub const fn to_pattern(self, seed: u64) -> PowerOnRamPattern {
        match self {
            Self::AllZero => PowerOnRamPattern::AllZero,
            Self::AllFf => PowerOnRamPattern::AllFf,
            Self::Alternating => PowerOnRamPattern::Alternating4Bytes,
            Self::Seeded => PowerOnRamPattern::DeterministicPattern(seed),
        }
    }
}

/// Full boot parameters for launching a resolved NES/Famicom session.
#[derive(Clone, Debug)]
pub struct NesBootOptions {
    pub palette_mode: NesPaletteMode,
    pub custom_palette: Option<NesCustomPalette>,
    pub crop: NesCropPreset,
    pub filter: NtscFilter,
    pub aspect: NesAspectMode,
    pub stereo: Nes3dView,
    pub region_choice: NesRegionChoice,
    pub console_choice: NesConsoleChoice,
    pub power_on_ram_seed: u64,
    pub run_ahead: Option<NonZeroU8>,
    pub port_devices: [u32; 2],
    pub conflicting_board_override: bool,
    pub machine_altering_options: Vec<String>,
}

impl Default for NesBootOptions {
    fn default() -> Self {
        Self {
            palette_mode: NesPaletteMode::Auto,
            custom_palette: None,
            crop: NesCropPreset::Ntsc8,
            filter: NtscFilter::Off,
            aspect: NesAspectMode::NativePar,
            stereo: Nes3dView::Off,
            region_choice: NesRegionChoice::Auto,
            console_choice: NesConsoleChoice::Auto,
            power_on_ram_seed: 0x544f_5045_4d55_0001,
            run_ahead: None,
            port_devices: [NES_JOYPAD, NES_JOYPAD],
            conflicting_board_override: false,
            machine_altering_options: Vec::new(),
        }
    }
}

/// Presentation for the Famicom 3D System adapter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Nes3dView {
    #[default]
    Off,
    RedBlue,
    RedCyan,
    GreenMagenta,
    SideBySide,
}

impl Nes3dView {
    const VALUES: [(Self, &'static str, &'static str); 5] = [
        (Self::Off, "off", "Off"),
        (Self::RedBlue, "anaglyph-red-blue", "Red/blue glasses"),
        (Self::RedCyan, "anaglyph-red-cyan", "Red/cyan glasses"),
        (
            Self::GreenMagenta,
            "anaglyph-green-magenta",
            "Green/magenta glasses",
        ),
        (Self::SideBySide, "side-by-side", "Side by side"),
    ];

    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::VALUES
            .into_iter()
            .find_map(|(view, value, _)| (value == key).then_some(view))
    }

    fn key(self) -> &'static str {
        Self::VALUES
            .into_iter()
            .find_map(|(view, key, _)| (view == self).then_some(key))
            .unwrap_or("off")
    }

    const fn mode(self) -> Option<Stereo> {
        match self {
            Self::Off => None,
            Self::RedBlue => Some(Stereo::Anaglyph(Anaglyph::RedBlue)),
            Self::RedCyan => Some(Stereo::Anaglyph(Anaglyph::RedCyan)),
            Self::GreenMagenta => Some(Stereo::Anaglyph(Anaglyph::GreenMagenta)),
            Self::SideBySide => Some(Stereo::SideBySide),
        }
    }
}

/// Typed refusal constructing a desktop [`NesSession`].
#[derive(Debug)]
pub enum NesBootError {
    PowerOn(NesPowerOnError),
    Integrity(DebugError),
    Load(LoadError),
}

impl core::fmt::Display for NesBootError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::PowerOn(error) => write!(f, "Could not boot NES session: {error:?}"),
            Self::Integrity(error) => write!(f, "NES integrity gate refused launch: {error:?}"),
            Self::Load(error) => write!(f, "{error}"),
        }
    }
}

impl core::error::Error for NesBootError {}

pub(super) struct RebootSource {
    pub(super) rom_bytes: Box<[u8]>,
    pub(super) explicit_fields: HardwareFields,
    /// The fields that the running cartridge was loaded with: the explicit
    /// ones and the choices of region and console.
    pub(super) loaded_fields: HardwareFields,
    pub(super) patch_digests: Vec<[u8; 32]>,
    tape: Option<NesTapeImage>,
    family_basic: bool,
    pub(super) instance: NonZeroU64,
    pub(super) base_profile: NesConsoleProfile,
}

struct FieldArenas {
    lines: Box<[SourceLine]>,
    spans: Box<[SourceSpan]>,
    codes: Box<[PixelCode]>,
}

impl FieldArenas {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); MAX_FIELD_LINES].into_boxed_slice(),
            spans: vec![SourceSpan::default(); MAX_FIELD_SPANS].into_boxed_slice(),
            codes: vec![PixelCode(0); MAX_FIELD_CODES].into_boxed_slice(),
        }
    }
}

pub(super) struct NesDesktop {
    pub(super) info: CoreInfo,
    pub(super) caps: SessionCaps,
    pub(super) option_categories: Vec<OptionCategory>,
    pub(super) option_defs: Vec<OptionDef>,
    pub(super) port1_devices: Vec<PortDevice>,
    pub(super) port2_devices: Vec<PortDevice>,
    pub(super) active_ports: [u32; 2],
    pub(super) palette_mode: NesPaletteMode,
    pub(super) custom_palette: Option<NesCustomPalette>,
    pub(super) crop_preset: NesCropPreset,
    pub(super) presentation: NesPresentationSettings,
    pub(super) region_choice: NesRegionChoice,
    pub(super) console_choice: NesConsoleChoice,
    pub(super) power_on_ram_seed: u64,
    pub(super) conflicting_board_override: bool,
    pub(super) machine_altering_options: Vec<String>,
    pub(super) reboot: Option<RebootSource>,
    /// What the battery or the disk held at power-on.
    pub(super) power_on_save: Option<Vec<u8>>,
    pub(super) profiling: Option<Callbacks>,
    presenter: NesPresenter,
    stereo: Nes3dView,
    eyes: EyeHistory,
    shutter_generation: Option<u64>,
    arenas: FieldArenas,
    xrgb: Vec<[u8; 4]>,
    width: u32,
    height: u32,
    aspect: Ratio,
    field_info: Option<FieldInfo>,
    field_index: u64,
    wram_mirror: [u8; 2048],
}

impl NesDesktop {
    pub(super) fn new(config: NesConfig, opts: NesBootOptions) -> Self {
        let (option_categories, option_defs) = nes_option_schema();
        let rev = PpuRevision::from_timing(config.profile.timing());
        let crop = opts.crop.crop();
        let (width, height) = crop
            .dimensions()
            .unwrap_or((NES_ACTIVE_WIDTH, NES_ACTIVE_HEIGHT));
        let par = crate::nes_video::pixel_aspect_ratio(rev, opts.aspect);
        let aspect = crate::nes_video::display_aspect_ratio(width, height, par);
        let palette = resolve_palette(rev, opts.palette_mode, opts.custom_palette.as_ref());
        let presentation = NesPresentationSettings {
            palette,
            filter: opts.filter,
            crop,
            aspect: opts.aspect,
        };
        Self {
            info: CoreInfo {
                name: "TopEmu NES / Famicom".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["NES / Famicom".into()],
                content_types: ["nes", "unf", "unif"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
            },
            caps: SessionCaps {
                probe: true,
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            option_categories,
            option_defs,
            port1_devices: port1_device_catalog(config.profile),
            port2_devices: port2_device_catalog(config.profile, config.family_basic),
            active_ports: [NES_JOYPAD, NES_JOYPAD],
            palette_mode: opts.palette_mode,
            custom_palette: opts.custom_palette,
            crop_preset: opts.crop,
            presentation,
            region_choice: opts.region_choice,
            console_choice: opts.console_choice,
            power_on_ram_seed: opts.power_on_ram_seed,
            conflicting_board_override: opts.conflicting_board_override,
            machine_altering_options: opts.machine_altering_options,
            reboot: None,
            power_on_save: None,
            profiling: None,
            presenter: NesPresenter::new(),
            stereo: opts.stereo,
            eyes: EyeHistory::default(),
            shutter_generation: None,
            arenas: FieldArenas::new(),
            xrgb: vec![[0; 4]; usize::try_from(width * height).unwrap_or(0)],
            width,
            height,
            aspect,
            field_info: None,
            field_index: 0,
            wram_mirror: [0; 2048],
        }
    }

    pub(super) fn sync_palette(&mut self, config: NesConfig) {
        self.eyes.clear();
        let rev = PpuRevision::from_timing(config.profile.timing());
        self.presentation.palette =
            resolve_palette(rev, self.palette_mode, self.custom_palette.as_ref());
        let (width, height) = self
            .presentation
            .crop
            .dimensions()
            .unwrap_or((NES_ACTIVE_WIDTH, NES_ACTIVE_HEIGHT));
        let par = crate::nes_video::pixel_aspect_ratio(rev, self.presentation.aspect);
        self.width = width;
        self.height = height;
        self.aspect = crate::nes_video::display_aspect_ratio(width, height, par);
    }

    fn render_output(
        &mut self,
        output: &NesOutput,
        meta: NesVideoMetadata,
        start: Time,
        end: Time,
        aligned: bool,
        shutter: Option<(Option<ShutterEye>, u64)>,
    ) -> bool {
        let rev = PpuRevision::from_timing(meta.timing);
        let dot_ticks = rev.dot_ticks();
        let vblank_line = rev.vblank_start_line();
        let standard = match rev {
            PpuRevision::Rp2c02g => VideoStandard::Ntsc,
            PpuRevision::Rp2c07 | PpuRevision::Ua6538 => VideoStandard::Pal,
        };
        let core_info = CoreFieldInfo {
            index: self.field_index,
            complete: true,
            aperture: Aperture::FullRaster,
            standard,
            start: start.edge,
            end: end.edge,
            parity: Parity::Progressive,
            aligned,
            start_cut: None,
        };

        let mut writer = FieldWriter::new(
            &mut self.arenas.lines,
            &mut self.arenas.spans,
            &mut self.arenas.codes,
        );
        let mut first_origin: Option<u64> = None;
        for (span, codes) in output.video() {
            if first_origin.is_none() {
                first_origin = Some(if span.raster == vblank_line {
                    span.start.saturating_sub(dot_ticks)
                } else {
                    span.start
                });
            }
            writer.span(span, codes);
        }
        let field = writer.finish_source(
            core_info,
            SourceId::NesPpu,
            first_origin.unwrap_or(start.edge),
        );
        let complete = field.info.complete;
        let scope = self.profiling.map(|hooks| hooks.scope(Stage::NesVideo));
        let mut paired = false;
        if let Some(presented) = self.presenter.present(&field, meta, &self.presentation) {
            self.width = presented.width();
            self.height = presented.height();
            self.aspect = presented.display_aspect();
            let px_count = usize::try_from(self.width * self.height).unwrap_or(0);
            self.xrgb.clear();
            self.xrgb.reserve(px_count);
            for chunk in presented.xrgb8888_bytes().chunks_exact(4) {
                self.xrgb.push([chunk[0], chunk[1], chunk[2], chunk[3]]);
            }
            let pixel_aspect = presented.pixel_aspect();
            if let Some(shutter) = shutter {
                // A field resumed after loading during active video may be a suffix.
                let full_picture = output
                    .video()
                    .next()
                    .is_some_and(|(span, _)| span.raster >= vblank_line);
                paired = self.present_stereo(shutter, pixel_aspect, aligned && full_picture);
            }
            if let Some(hooks) = self.profiling {
                hooks.work(Stage::NesVideo, u64::from(self.height));
            }
            self.field_info = Some(FieldInfo {
                index: self.field_index,
                start,
                end,
                parity: Parity::Progressive,
                aligned,
                start_cut: None,
                complete,
                standard,
                aperture: Aperture::FullRaster,
            });
        }
        drop(scope);
        paired
    }

    fn present_stereo(
        &mut self,
        (eye, generation): (Option<ShutterEye>, u64),
        pixel_aspect: Ratio,
        full_picture: bool,
    ) -> bool {
        if self.shutter_generation != Some(generation) || eye.is_none() {
            self.eyes.clear();
        }
        self.shutter_generation = Some(generation);
        let Some((eye, mode)) = eye.zip(self.stereo.mode()).filter(|_| full_picture) else {
            return false;
        };
        let paired = self.eyes.present_packed(
            &mut self.xrgb,
            usize::try_from(self.width).unwrap_or(0),
            self.field_index,
            eye,
            mode,
            EyeOrder::Normal,
        );
        if paired && matches!(mode, Stereo::SideBySide) {
            self.width *= 2;
            self.aspect =
                crate::nes_video::display_aspect_ratio(self.width, self.height, pixel_aspect);
        }
        paired
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        let field = self.field_info.as_ref()?;
        let expected = usize::try_from(self.width.checked_mul(self.height)?).ok()?;
        let pixels = self.xrgb.get(..expected)?;
        Some(FrameRef {
            pixels: pixels.as_flattened(),
            width: self.width,
            height: self.height,
            pitch: self.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: self.aspect,
            field: Some(field),
        })
    }

    /// The shown picture for the rewind history, if it belongs to `cut`. With
    /// run-ahead it is the predicted one, as on screen.
    fn store_picture(&self, cut: Time) -> Option<StoredPicture> {
        let info = self.field_info.filter(|info| info.end == cut)?;
        let pixels = HostedRewindPicture::copy_of(&self.frame()?);
        Some(StoredPicture::new(Arc::new(pixels), info))
    }

    /// Show the picture of a rewind cut. A damaged picture loses only itself:
    /// the machine state is intact.
    pub(super) fn restore_picture(&mut self, stored: &StoredPicture) {
        let Ok(picture) = stored.pixels() else {
            return;
        };
        self.xrgb.clear();
        self.xrgb.extend(
            picture
                .pixels
                .chunks_exact(4)
                .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]]),
        );
        self.width = picture.width;
        self.height = picture.height;
        self.aspect = picture.aspect;
        self.field_info = Some(stored.about);
    }

    pub(super) fn clear_shutter_history(&mut self) {
        self.eyes.clear();
        self.shutter_generation = None;
    }

    pub(super) fn clear_picture(&mut self) {
        self.clear_shutter_history();
        self.xrgb.fill([0; 4]);
        self.field_info = None;
    }

    pub(super) fn sync_wram_mirror(&mut self, system: &System<Nes>) {
        for (addr, slot) in self.wram_mirror.iter_mut().enumerate() {
            if let Ok(addr16) = u16::try_from(addr) {
                *slot = system.peek_cpu(addr16);
            }
        }
    }

    /// The size of the raster that the crop leaves, before any filter.
    fn crop_size(&self) -> (u32, u32) {
        let crop = self.presentation.crop;
        crop.dimensions()
            .unwrap_or((NES_ACTIVE_WIDTH, NES_ACTIVE_HEIGHT))
    }

    pub(super) fn sync_ports(&mut self, system: &System<Nes>) {
        let cfg = system.nes_config();
        // A change that waits for the next run is what later input is for.
        let (jacks, expansion) = system.nes_effective_devices();
        self.port1_devices = port1_device_catalog(cfg.profile);
        self.port2_devices = port2_device_catalog(cfg.profile, cfg.family_basic);
        self.active_ports[0] = port_device_id(jacks[0]);
        self.active_ports[1] = match expansion {
            NesExpansionDevice::Unplugged => port_device_id(jacks[1]),
            NesExpansionDevice::Zapper => NES_ZAPPER,
            NesExpansionDevice::Hori4Players => NES_HORI_4P,
            NesExpansionDevice::Vaus => NES_VAUS,
            NesExpansionDevice::FamilyTrainerSideB => NES_FAMILY_TRAINER_B,
            NesExpansionDevice::FamilyTrainerSideA => NES_FAMILY_TRAINER_A,
            NesExpansionDevice::SnesMousePort1 | NesExpansionDevice::SnesMousePort2 => {
                NES_SNES_MOUSE
            }
        };
    }
}

/// Whether a port of this console takes the device. The second port of a
/// Famicom is its expansion port and, on an AV Famicom, also a jack.
fn port_takes(profile: NesConsoleProfile, port: usize, device: u32) -> bool {
    let famicom = profile.has_famicom_expansion();
    let expansion = famicom && port == 1;
    let jack = profile != NesConsoleProfile::FamicomRf;
    match device {
        NES_JOYPAD => true,
        NES_FOUR_SCORE => jack,
        NES_HORI_4P | NES_FAMILY_TRAINER_B | NES_FAMILY_TRAINER_A => expansion,
        NES_ZAPPER | NES_VAUS => expansion || !famicom,
        NES_POWER_PAD_B | NES_POWER_PAD_A => !famicom,
        NES_SNES_MOUSE => expansion || jack,
        _ => false,
    }
}

/// The devices that two choices leave plugged in, as if the second one was made
/// after the first. A port keeps its pad when it does not take the device.
///
/// A Four Score is in both jacks: it takes the place of what was in the first
/// one, and another device in a jack takes it out of both. The result gives
/// itself again.
fn plugged_in(profile: NesConsoleProfile, chosen: [u32; 2]) -> [u32; 2] {
    let [first, second] = [0, 1].map(|port| {
        if port_takes(profile, port, chosen[port]) {
            chosen[port]
        } else {
            NES_JOYPAD
        }
    });
    let second_in_jack = !profile.has_famicom_expansion() || second == NES_SNES_MOUSE;
    match (first, second) {
        (_, NES_FOUR_SCORE) | (NES_FOUR_SCORE, NES_JOYPAD) => [NES_FOUR_SCORE; 2],
        (NES_FOUR_SCORE, _) if second_in_jack => [NES_JOYPAD, second],
        _ => [first, second],
    }
}

const fn port_device_id(device: NesPortDevice) -> u32 {
    match device {
        NesPortDevice::Unplugged | NesPortDevice::StandardPad => NES_JOYPAD,
        NesPortDevice::Zapper => NES_ZAPPER,
        NesPortDevice::FourScore => NES_FOUR_SCORE,
        NesPortDevice::Vaus => NES_VAUS,
        NesPortDevice::PowerPadSideB => NES_POWER_PAD_B,
        NesPortDevice::PowerPadSideA => NES_POWER_PAD_A,
        NesPortDevice::SnesMouse => NES_SNES_MOUSE,
    }
}

fn port_device(id: u32, label: &str) -> PortDevice {
    PortDevice {
        id,
        label: label.into(),
    }
}

fn port1_device_catalog(profile: NesConsoleProfile) -> Vec<PortDevice> {
    let mut devices = vec![port_device(NES_JOYPAD, "NES / Famicom Controller")];
    match profile {
        NesConsoleProfile::FamicomRf => {}
        NesConsoleProfile::AvFamicom => {
            devices.push(port_device(NES_FOUR_SCORE, "Four Score (4P)"));
            devices.push(port_device(NES_SNES_MOUSE, "SNES Mouse"));
        }
        NesConsoleProfile::Nes001
        | NesConsoleProfile::Nes101
        | NesConsoleProfile::PalNes
        | NesConsoleProfile::Dendy => {
            devices.push(port_device(NES_ZAPPER, "Zapper"));
            devices.push(port_device(NES_FOUR_SCORE, "Four Score (4P)"));
            devices.push(port_device(NES_VAUS, "Arkanoid Vaus"));
            devices.push(port_device(NES_POWER_PAD_B, "Power Pad (Side B)"));
            devices.push(port_device(NES_POWER_PAD_A, "Power Pad (Side A)"));
            devices.push(port_device(NES_SNES_MOUSE, "SNES Mouse"));
        }
    }
    devices
}

fn port2_device_catalog(profile: NesConsoleProfile, family_basic: bool) -> Vec<PortDevice> {
    let mut devices = vec![port_device(NES_JOYPAD, "NES / Famicom Controller")];
    match profile {
        NesConsoleProfile::FamicomRf => {
            if !family_basic {
                devices.push(port_device(NES_ZAPPER, "Zapper"));
                devices.push(port_device(NES_HORI_4P, "Hori 4 Players Adapter"));
                devices.push(port_device(NES_VAUS, "Arkanoid Vaus"));
                devices.push(port_device(NES_FAMILY_TRAINER_B, "Family Trainer (Side B)"));
                devices.push(port_device(NES_FAMILY_TRAINER_A, "Family Trainer (Side A)"));
                devices.push(port_device(NES_SNES_MOUSE, "SNES Mouse"));
            }
        }
        NesConsoleProfile::AvFamicom => {
            devices.push(port_device(NES_FOUR_SCORE, "Four Score (4P)"));
            devices.push(port_device(NES_SNES_MOUSE, "SNES Mouse"));
            if !family_basic {
                devices.push(port_device(NES_ZAPPER, "Zapper"));
                devices.push(port_device(NES_HORI_4P, "Hori 4 Players Adapter"));
                devices.push(port_device(NES_VAUS, "Arkanoid Vaus"));
                devices.push(port_device(NES_FAMILY_TRAINER_B, "Family Trainer (Side B)"));
                devices.push(port_device(NES_FAMILY_TRAINER_A, "Family Trainer (Side A)"));
            }
        }
        NesConsoleProfile::Nes001
        | NesConsoleProfile::Nes101
        | NesConsoleProfile::PalNes
        | NesConsoleProfile::Dendy => {
            devices.push(port_device(NES_ZAPPER, "Zapper"));
            devices.push(port_device(NES_FOUR_SCORE, "Four Score (4P)"));
            devices.push(port_device(NES_VAUS, "Arkanoid Vaus"));
            devices.push(port_device(NES_POWER_PAD_B, "Power Pad (Side B)"));
            devices.push(port_device(NES_POWER_PAD_A, "Power Pad (Side A)"));
            devices.push(port_device(NES_SNES_MOUSE, "SNES Mouse"));
        }
    }
    devices
}

/// Parse a `nes.port1` / `nes.port2` option key into a NES `PortSet` device ID.
#[must_use]
pub fn nes_port_device_from_option(value: &str) -> Option<u32> {
    match value {
        "pad" => Some(NES_JOYPAD),
        "zapper" => Some(NES_ZAPPER),
        "four-score" => Some(NES_FOUR_SCORE),
        "hori-4p" => Some(NES_HORI_4P),
        "vaus" => Some(NES_VAUS),
        "power-pad-b" => Some(NES_POWER_PAD_B),
        "power-pad-a" => Some(NES_POWER_PAD_A),
        "family-trainer-b" => Some(NES_FAMILY_TRAINER_B),
        "family-trainer-a" => Some(NES_FAMILY_TRAINER_A),
        "snes-mouse" => Some(NES_SNES_MOUSE),
        _ => None,
    }
}

/// Convert a NES `PortSet` device ID back to its `nes.port1` / `nes.port2` option key.
#[must_use]
pub const fn nes_port_device_key(device: u32) -> &'static str {
    match device {
        NES_ZAPPER => "zapper",
        NES_FOUR_SCORE => "four-score",
        NES_HORI_4P => "hori-4p",
        NES_VAUS => "vaus",
        NES_POWER_PAD_B => "power-pad-b",
        NES_POWER_PAD_A => "power-pad-a",
        NES_FAMILY_TRAINER_B => "family-trainer-b",
        NES_FAMILY_TRAINER_A => "family-trainer-a",
        NES_SNES_MOUSE => "snes-mouse",
        _ => "pad",
    }
}

fn vaus_position_from_gun(x: u16, width: u32) -> u8 {
    let span = width.saturating_sub(1).max(1);
    let clamped = u32::from(x).min(span);
    let range = u32::from(VAUS_MAX_POS - VAUS_MIN_POS);
    let offset = (clamped * range + span / 2) / span;
    VAUS_MIN_POS.saturating_add(u8::try_from(offset).unwrap_or(VAUS_MAX_POS - VAUS_MIN_POS))
}

const fn map_port_event_error(err: EventError) -> ControlError {
    match err {
        EventError::Refused => ControlError::Refused,
        _ => ControlError::Unsupported,
    }
}

fn resolve_palette(
    rev: PpuRevision,
    mode: NesPaletteMode,
    custom: Option<&NesCustomPalette>,
) -> NesPalette {
    match mode {
        NesPaletteMode::Auto => NesPalette::default_for_revision(rev),
        NesPaletteMode::NtscV1 => NesPalette::default_ntsc(),
        NesPaletteMode::PalV1 => NesPalette::default_pal(),
        NesPaletteMode::Custom => custom
            .cloned()
            .map_or_else(|| NesPalette::default_for_revision(rev), NesPalette::Custom),
    }
}

fn decode_hex_bytes(hex: &str) -> Option<Vec<u8>> {
    let bytes = hex.as_bytes();
    if bytes.len() & 1 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Encode raw `.pal` bytes as lowercase hex for live [`NES_PALETTE_DATA_KEY`] transfer.
#[must_use]
pub fn encode_pal_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

const fn project_console_profile(
    base: NesConsoleProfile,
    region: NesRegionChoice,
    console: NesConsoleChoice,
) -> NesConsoleProfile {
    if let Some(explicit) = console.profile() {
        return match region {
            NesRegionChoice::Auto => explicit,
            NesRegionChoice::Pal => NesConsoleProfile::PalNes,
            NesRegionChoice::Dendy => NesConsoleProfile::Dendy,
            NesRegionChoice::Ntsc => match explicit {
                NesConsoleProfile::PalNes | NesConsoleProfile::Dendy => NesConsoleProfile::Nes001,
                ntsc => ntsc,
            },
        };
    }
    match region {
        NesRegionChoice::Auto => base,
        NesRegionChoice::Ntsc => match base {
            NesConsoleProfile::PalNes | NesConsoleProfile::Dendy => NesConsoleProfile::Nes001,
            ntsc => ntsc,
        },
        NesRegionChoice::Pal => NesConsoleProfile::PalNes,
        NesRegionChoice::Dendy => NesConsoleProfile::Dendy,
    }
}

impl NesSession {
    /// Boot a resolved cartridge (NROM, Discrete, MMC1, MMC3) with full
    /// desktop options and optional ADR-0005 integrity claim enforcement.
    ///
    /// # Errors
    /// Refuses non-stock NES options under claims, incompatible geometry, or
    /// unimplemented boards before mutating any state.
    #[allow(clippy::too_many_arguments)] // Distinct boot config, media, desktop options, and integrity claim.
    pub fn boot_resolved(
        config: NesConfig,
        resolved: &ResolvedCartridge<'_>,
        rom_bytes: Box<[u8]>,
        explicit_fields: HardwareFields,
        media: NesBootMedia<'_>,
        opts: NesBootOptions,
        claim: Option<IntegrityClaim>,
        instance: NonZeroU64,
    ) -> Result<Self, NesBootError> {
        let run_ahead = opts.run_ahead;
        let rom_sha1 = System::<Nes>::nes_payload_sha1(&rom_bytes);
        let system = System::nes_power_on_resolved(config, resolved, media, instance)
            .map_err(NesBootError::PowerOn)?;
        let mut session = Self::from_system_with_options(system, opts);
        session.rom_sha1 = rom_sha1;
        session.desktop.reboot = Some(RebootSource {
            rom_bytes,
            explicit_fields,
            loaded_fields: explicit_fields,
            patch_digests: media.patch_digests.to_vec(),
            tape: media.tape.cloned(),
            family_basic: config.family_basic,
            instance,
            base_profile: config.profile,
        });
        if let Some(depth) = run_ahead {
            session.run_ahead = Some(depth);
        }
        if let Some(claim) = claim {
            session
                .enter_integrity_claim(claim)
                .map_err(NesBootError::Integrity)?;
        }
        Ok(session)
    }

    /// Construct a [`NesSession`] around an already-powered `System<Nes>` with
    /// explicit desktop presentation and integrity metadata.
    #[must_use]
    pub fn from_system_with_options(system: System<Nes>, opts: NesBootOptions) -> Self {
        let initial_ports = opts.port_devices;
        let config = system.nes_config();
        let mut desktop = Box::new(NesDesktop::new(config, opts));
        desktop.sync_wram_mirror(&system);
        let mut saves = system.nes_fds().map_or_else(
            || super::saves::Saves::new(system.nes_initial_battery_ram()),
            |board| super::saves::Saves::with_disk(board, system.cut().edge == 0),
        );
        if system.nes_fds().is_some() {
            desktop.info.systems = vec!["Famicom Disk System".into()];
            desktop.info.content_types = vec!["fds".into(), "qd".into()];
        }
        saves.reset_field(system.nes_battery_ram());
        desktop.power_on_save = super::replay::power_on_save(&system);
        let mut session = Self {
            states: Box::new(super::state::States::new(&system)),
            saves,
            opening: system.cut(),
            confirmed_tape_cut: None,
            system,
            prefix: NesOutput::default(),
            retained: NesOutput::default(),
            rewind: None,
            prediction: None,
            run_ahead: None,
            cheats: top_cheats::Patches::new(),
            rom_sha1: None,
            gate: crate::IntegrityGate::default(),
            observed_field: false,
            debugger: None,
            next_debug_id: 1,
            faults: None,
            symbols: None,
            desktop,
        };
        session.sync_extra_sprites();
        session.plug_in(initial_ports);
        session
    }

    /// Verify ADR-0005 claim eligibility for every NES-specific option.
    ///
    /// # Errors
    /// Refuses non-stock expansion audio mods, non-stock NROM PRG-RAM overrides,
    /// conflicting board overrides, machine-altering options, and timeline
    /// modifications (`run_ahead`, a debugger) or active guest-fault detectors.
    pub fn check_integrity_eligibility(&self) -> Result<(), DebugError> {
        if !self.cheats.is_empty() {
            return Err(DebugError::IntegrityOption("NES cheats are enabled."));
        }
        let cfg = self.system.nes_config();
        if cfg.expansion_routing != cfg.profile.default_expansion_routing() {
            return Err(DebugError::IntegrityOption(CLAIM_EXP_MOD));
        }
        if cfg.nrom_prg_ram != NromPrgRamPolicy::HeaderOnly {
            return Err(DebugError::IntegrityOption(CLAIM_NROM_RAM));
        }
        if self.desktop.conflicting_board_override {
            return Err(DebugError::IntegrityOption(CLAIM_BOARD_CONFLICT));
        }
        if !self.desktop.machine_altering_options.is_empty() {
            return Err(DebugError::IntegrityOption(CLAIM_MACHINE_ALTERING));
        }
        if self.nes_faults_enabled() {
            return Err(DebugError::IntegrityOption(
                "NES guest-fault detectors are enabled.",
            ));
        }
        if self.run_ahead.is_some() || self.debugger.is_some() {
            return Err(DebugError::IntegrityOption(
                "NES timeline modifications are enabled.",
            ));
        }
        Ok(())
    }

    /// Enable or leave `Hardcore` integrity mode (runtime driver contract).
    ///
    /// # Errors
    /// Refuses non-stock options or non-cold-boot timelines when enabling.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.gate.active_claim().is_some()
    }

    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.gate.outside_writes
    }

    /// Exact rational half-master tick rate (`472,500,000 / 11` NTSC,
    /// `53,203,425 / 1` PAL/Dendy; ADR-0029 §2.2).
    #[must_use]
    pub const fn ticks_per_second_ratio(&self) -> Ratio {
        match self.system.machine().config().profile {
            NesConsoleProfile::Nes001
            | NesConsoleProfile::Nes101
            | NesConsoleProfile::FamicomRf
            | NesConsoleProfile::AvFamicom => NTSC_TICKS_RATIO,
            NesConsoleProfile::PalNes | NesConsoleProfile::Dendy => PAL_TICKS_RATIO,
        }
    }

    /// Rounded integer tick rate fallback (prefer [`Self::ticks_per_second_ratio`]).
    #[must_use]
    pub const fn ticks_per_second(&self) -> NonZeroU64 {
        match self.system.machine().config().profile {
            NesConsoleProfile::Nes001
            | NesConsoleProfile::Nes101
            | NesConsoleProfile::FamicomRf
            | NesConsoleProfile::AvFamicom => NTSC_TICKS_HZ,
            NesConsoleProfile::PalNes | NesConsoleProfile::Dendy => PAL_TICKS_HZ,
        }
    }

    /// Active presentation settings (ADR-0005 final presentation).
    #[must_use]
    pub const fn presentation(&self) -> &NesPresentationSettings {
        &self.desktop.presentation
    }

    /// Live-import a 192-byte or 1,536-byte `.pal` file (ADR-0005 final
    /// presentation; admitted under all integrity claims).
    ///
    /// # Errors
    /// Returns [`NesPalError::InvalidLength`] on malformed `.pal` sizes.
    pub fn set_custom_palette(&mut self, bytes: &[u8]) -> Result<(), NesPalError> {
        let custom = NesCustomPalette::from_pal_bytes(bytes)?;
        self.desktop.custom_palette = Some(custom);
        self.desktop.palette_mode = NesPaletteMode::Custom;
        self.desktop.sync_palette(self.system.nes_config());
        self.re_present_retained();
        Ok(())
    }

    /// Show the picture as `options` say, apart from the crop: a light gun
    /// points inside that one, so it belongs to the machine of a movie.
    pub fn set_picture(&mut self, options: &NesBootOptions) {
        self.desktop.palette_mode = options.palette_mode;
        self.desktop
            .custom_palette
            .clone_from(&options.custom_palette);
        self.desktop.presentation.filter = options.filter;
        self.desktop.presentation.aspect = options.aspect;
        self.desktop.stereo = options.stereo;
        self.desktop.sync_palette(self.system.nes_config());
        self.re_present_retained();
    }

    /// Attach or detach desktop performance profiling hooks.
    pub fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.desktop.profiling = hooks;
    }

    /// Most recently presented software picture.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.desktop.frame()
    }

    /// Map the presented (overscan-cropped) picture to the active raster grid
    /// for mouse-driven Zapper aiming; `CoreSession::push_event` adds the crop
    /// origin to recover canonical `256×240` PPU aperture coordinates.
    ///
    /// The beam counts pixels of the crop and not of the drawn picture, which
    /// is twice as wide with two eyes side by side: an aim in a movie means the
    /// same with and without them. The first eye takes the aim.
    #[must_use]
    pub fn gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let frame = self.retained_picture()?;
        let (width, height) = self.desktop.crop_size();
        let two_eyes =
            self.desktop.stereo == Nes3dView::SideBySide && frame.width == width.saturating_mul(2);
        Some(top_host_api::GunGeometry {
            source: [frame.width, frame.height],
            active: [
                0,
                0,
                if two_eyes { width } else { frame.width },
                frame.height,
            ],
            beam: [
                u16::try_from(width).unwrap_or(u16::MAX),
                u16::try_from(height).unwrap_or(u16::MAX),
            ],
        })
    }

    fn next_topology_cut(&self) -> Time {
        let cut = self.cut();
        if cut.edge == 0 || self.system.nes_at_frame_cut() {
            cut
        } else {
            self.system.next_frame_cut()
        }
    }

    /// Plug the chosen devices into a console that has not run. Each change
    /// waits in the state of the machine, so there is one for each device: the
    /// ports that the console then reports queue the same changes again.
    fn plug_in(&mut self, chosen: [u32; 2]) {
        let devices = plugged_in(self.system.nes_config().profile, chosen);
        for (port, device) in devices.into_iter().enumerate() {
            let second_half = port == 1 && device == NES_FOUR_SCORE;
            if device != NES_JOYPAD && !second_half {
                let _ = self.set_port_device(port, device, None);
            }
        }
    }

    /// The devices that later input is for are read back from the machine, so
    /// a session that starts from its state has the same ones.
    fn set_port_device(
        &mut self,
        port: usize,
        device: u32,
        at: Option<Time>,
    ) -> Result<(), ControlError> {
        let attached = self.attach_device(port, device, at);
        self.desktop.sync_ports(&self.system);
        attached
    }

    fn attach_device(
        &mut self,
        port: usize,
        device: u32,
        at: Option<Time>,
    ) -> Result<(), ControlError> {
        if self.gate.active_claim() == Some(IntegrityClaim::Verify) {
            return Err(ControlError::Refused);
        }
        let profile = self.system.nes_config().profile;
        // The most changes that one device needs. Either all of them wait in
        // the state or none does.
        if port > 1 || !port_takes(profile, port, device) || self.system.nes_event_room() < 3 {
            return Err(ControlError::Unsupported);
        }
        let is_famicom = profile.has_famicom_expansion();
        // It is in both jacks, and the second port may report another device.
        let was_four_score = self.desktop.active_ports[0] == NES_FOUR_SCORE;
        let target = at.unwrap_or_else(|| self.next_topology_cut());
        // The second port of a Famicom reports what is in the expansion port,
        // so a device for the jack takes that out.
        let expansion = match device {
            NES_JOYPAD | NES_FOUR_SCORE => false,
            NES_SNES_MOUSE => profile == NesConsoleProfile::FamicomRf,
            _ => true,
        };
        if is_famicom && port == 1 && !expansion {
            self.push_port_event(
                Some(target),
                NesHostEvent::AttachExpansion(NesExpansionDevice::Unplugged),
            )
            .map_err(map_port_event_error)?;
        }
        match device {
            NES_JOYPAD => self.attach_joypad_port(port, profile, was_four_score, target)?,
            NES_FOUR_SCORE => {
                self.push_port_event(
                    Some(target),
                    NesHostEvent::AttachPort {
                        port: 0,
                        device: NesPortDevice::FourScore,
                    },
                )
                .map_err(map_port_event_error)?;
            }
            NES_HORI_4P | NES_FAMILY_TRAINER_B | NES_FAMILY_TRAINER_A => {
                let exp = match device {
                    NES_HORI_4P => NesExpansionDevice::Hori4Players,
                    NES_FAMILY_TRAINER_B => NesExpansionDevice::FamilyTrainerSideB,
                    _ => NesExpansionDevice::FamilyTrainerSideA,
                };
                self.push_port_event(Some(target), NesHostEvent::AttachExpansion(exp))
                    .map_err(map_port_event_error)?;
            }
            NES_ZAPPER | NES_VAUS if is_famicom => {
                let exp = if device == NES_ZAPPER {
                    NesExpansionDevice::Zapper
                } else {
                    NesExpansionDevice::Vaus
                };
                self.push_port_event(Some(target), NesHostEvent::AttachExpansion(exp))
                    .map_err(map_port_event_error)?;
            }
            NES_ZAPPER | NES_VAUS | NES_POWER_PAD_B | NES_POWER_PAD_A => {
                let jack = match device {
                    NES_ZAPPER => NesPortDevice::Zapper,
                    NES_VAUS => NesPortDevice::Vaus,
                    NES_POWER_PAD_B => NesPortDevice::PowerPadSideB,
                    _ => NesPortDevice::PowerPadSideA,
                };
                self.attach_jack_replacing_four_score(port, jack, was_four_score, target)?;
            }
            NES_SNES_MOUSE if profile == NesConsoleProfile::FamicomRf => {
                self.push_port_event(
                    Some(target),
                    NesHostEvent::AttachExpansion(NesExpansionDevice::SnesMousePort2),
                )
                .map_err(map_port_event_error)?;
            }
            NES_SNES_MOUSE => {
                self.attach_jack_replacing_four_score(
                    port,
                    NesPortDevice::SnesMouse,
                    was_four_score,
                    target,
                )?;
            }
            _ => return Err(ControlError::Unsupported),
        }
        Ok(())
    }

    fn attach_joypad_port(
        &mut self,
        port: usize,
        profile: NesConsoleProfile,
        was_four_score: bool,
        target: Time,
    ) -> Result<(), ControlError> {
        if profile != NesConsoleProfile::FamicomRf {
            self.attach_jack_replacing_four_score(
                port,
                NesPortDevice::StandardPad,
                was_four_score,
                target,
            )?;
        }
        Ok(())
    }

    fn attach_jack_replacing_four_score(
        &mut self,
        port: usize,
        device: NesPortDevice,
        was_four_score: bool,
        target: Time,
    ) -> Result<(), ControlError> {
        let port_u8 = u8::try_from(port).map_err(|_| ControlError::Unsupported)?;
        let other_u8 = 1u8 - port_u8;
        self.push_port_event(
            Some(target),
            NesHostEvent::AttachPort {
                port: port_u8,
                device,
            },
        )
        .map_err(map_port_event_error)?;
        if was_four_score {
            self.push_port_event(
                Some(target),
                NesHostEvent::AttachPort {
                    port: other_u8,
                    device: NesPortDevice::StandardPad,
                },
            )
            .map_err(map_port_event_error)?;
        }
        Ok(())
    }

    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.cut() == self.opening
    }

    /// Runtime-facing rewind configuration (`bool` contract matching sibling sessions).
    pub fn configure_rewind_runtime(&mut self, byte_limit: usize, fields: usize) -> bool {
        self.configure_rewind(byte_limit, fields).is_ok()
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.rewind
            .as_ref()
            .map_or((0, 0, false), crate::history::History::usage)
    }

    /// Keep the present cut with its picture, for async worker compression. The
    /// host calls this after each field that it wants in the history.
    ///
    /// # Errors
    /// Propagates positional state encoding errors.
    pub fn capture_rewind_for_worker(
        &mut self,
    ) -> Result<Option<crate::RewindCapture>, StateError> {
        if self.gate.check().is_err() {
            return Ok(None);
        }
        let cut = self.cut();
        let Some(history) = &mut self.rewind else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            // The worker still wants its bytes.
            return Ok(history.latest_capture());
        }
        if history.capture(&mut self.system, None)?.is_none() {
            return Ok(None);
        }
        // The cut stays without a picture that has no room.
        if let Some(picture) = self.desktop.store_picture(cut) {
            history.show_latest(Arc::new(picture));
        }
        Ok(history.latest_capture())
    }

    pub fn accept_rewind(&mut self, result: crate::RewindResult) -> bool {
        self.rewind
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    fn present_frame(
        &mut self,
        phase: ExecutionPhase,
        video: bool,
        start: Time,
        end: Time,
        aligned: bool,
    ) {
        let meta = self.system.nes_video_metadata();
        let stereo = phase != ExecutionPhase::Speculative && self.desktop.stereo != Nes3dView::Off;
        if stereo {
            let shutter = self.system.nes_picture_shutter();
            let paired = self.desktop.render_output(
                &self.retained,
                meta,
                start,
                end,
                aligned,
                Some(shutter),
            );
            // Present retained stereo when paired and predicted video when unpaired.
            if video
                && !paired
                && let Some(prediction) = self.prediction.as_ref().filter(|p| !p.output.is_empty())
            {
                self.desktop
                    .render_output(&prediction.output, meta, start, end, aligned, None);
            }
        } else if video {
            let prediction = self.prediction.as_ref().filter(|p| !p.output.is_empty());
            let output = prediction.map_or(&self.retained, |p| &p.output);
            self.desktop
                .render_output(output, meta, start, end, aligned, None);
        }
    }

    pub(super) fn re_present_retained(&mut self) {
        let output = self
            .prediction
            .as_ref()
            .filter(|p| !p.output.is_empty())
            .map_or(&self.retained, |p| &p.output);
        if output.is_empty() {
            return;
        }
        let meta = self.system.nes_video_metadata();
        let end = self.cut();
        let start = self.opening;
        self.desktop
            .render_output(output, meta, start, end, true, None);
    }

    fn apply_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        match key {
            NES_3D_KEY => {
                let stereo = Nes3dView::parse(value).ok_or(EventError::Unsupported)?;
                if self.desktop.stereo != stereo {
                    self.desktop.stereo = stereo;
                    self.desktop.eyes.clear();
                    self.re_present_retained();
                }
                Ok(())
            }
            NES_PALETTE_KEY => {
                let mode = NesPaletteMode::parse(value).ok_or(EventError::Unsupported)?;
                self.desktop.palette_mode = mode;
                self.desktop.sync_palette(self.system.nes_config());
                self.re_present_retained();
                Ok(())
            }
            NES_PALETTE_DATA_KEY => {
                let bytes = decode_hex_bytes(value).ok_or(EventError::Unsupported)?;
                self.set_custom_palette(&bytes)
                    .map_err(|_| EventError::Unsupported)
            }
            NES_OVERSCAN_CROP_KEY => {
                let preset = NesCropPreset::parse(value).ok_or(EventError::Unsupported)?;
                self.desktop.crop_preset = preset;
                self.desktop.presentation.crop = preset.crop();
                self.desktop.sync_palette(self.system.nes_config());
                self.re_present_retained();
                Ok(())
            }
            NES_NTSC_FILTER_KEY => {
                self.desktop.presentation.filter = match value {
                    "off" => NtscFilter::Off,
                    "composite" => NtscFilter::Composite,
                    _ => return Err(EventError::Unsupported),
                };
                self.desktop.eyes.clear();
                self.re_present_retained();
                Ok(())
            }
            NES_ASPECT_KEY => {
                self.desktop.presentation.aspect = match value {
                    "native" => NesAspectMode::NativePar,
                    "pal-11-8" => NesAspectMode::Pal11By8,
                    "square" => NesAspectMode::Square,
                    _ => return Err(EventError::Unsupported),
                };
                self.desktop.sync_palette(self.system.nes_config());
                self.re_present_retained();
                Ok(())
            }
            NES_RUN_AHEAD_KEY => {
                let depth = match value {
                    "0" => 0,
                    "1" => 1,
                    "2" => 2,
                    _ => return Err(EventError::Unsupported),
                };
                self.set_run_ahead(depth)
            }
            NES_PORT1_KEY | NES_PORT2_KEY => {
                let port = usize::from(key == NES_PORT2_KEY);
                let device = nes_port_device_from_option(value).ok_or(EventError::Unsupported)?;
                self.set_port_device(port, device, None)
                    .map_err(|err| match err {
                        ControlError::Refused => EventError::Refused,
                        _ => EventError::Unsupported,
                    })
            }
            _ => self.apply_machine_option(key, value),
        }
    }

    fn apply_machine_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        match key {
            NES_EXPANSION_AUDIO_MOD_KEY => {
                let routing = match value {
                    "off" => None,
                    "nes001-mod" => Some(ExpansionAudioRouting::Nes001ExpAudioMod),
                    "adapter-passthrough" => Some(ExpansionAudioRouting::AdapterPassthrough),
                    _ => return Err(EventError::Unsupported),
                };
                self.gate.check()?;
                self.gate.invalidate_cold_boot();
                let mut next = self.system.nes_config();
                next.expansion_routing =
                    routing.unwrap_or_else(|| next.profile.default_expansion_routing());
                self.reboot_with_config(next)
            }
            NES_SPRITE_LIMIT_KEY => {
                let enabled = match value {
                    "off" => false,
                    "on" => true,
                    _ => return Err(EventError::Unsupported),
                };
                if enabled {
                    self.gate.check()?;
                    if !self
                        .desktop
                        .machine_altering_options
                        .iter()
                        .any(|item| item == key)
                    {
                        self.desktop.machine_altering_options.push(key.into());
                    }
                    self.gate.invalidate_cold_boot();
                } else {
                    self.desktop
                        .machine_altering_options
                        .retain(|item| item != key);
                }
                self.sync_extra_sprites();
                self.invalidate_prediction();
                Ok(())
            }
            NES_REGION_KEY | NES_CONSOLE_KEY => {
                let before = (self.desktop.region_choice, self.desktop.console_choice);
                if key == NES_REGION_KEY {
                    let region = NesRegionChoice::parse(value).ok_or(EventError::Unsupported)?;
                    self.gate.check()?;
                    self.desktop.region_choice = region;
                } else {
                    let console = NesConsoleChoice::parse(value).ok_or(EventError::Unsupported)?;
                    self.gate.check()?;
                    self.desktop.console_choice = console;
                }
                let base = self
                    .desktop
                    .reboot
                    .as_ref()
                    .map_or(self.system.nes_config().profile, |r| r.base_profile);
                let profile = project_console_profile(
                    base,
                    self.desktop.region_choice,
                    self.desktop.console_choice,
                );
                let mut next = self.system.nes_config();
                let was_stock = next.expansion_routing == next.profile.default_expansion_routing();
                next.profile = profile;
                if was_stock {
                    next.expansion_routing = profile.default_expansion_routing();
                }
                self.reboot_with_config(next).inspect_err(|_| {
                    // The console that runs is still the one of before.
                    (self.desktop.region_choice, self.desktop.console_choice) = before;
                })
            }
            NES_POWER_ON_RAM_KEY => {
                let ram = NesPowerOnRamChoice::parse(value).ok_or(EventError::Unsupported)?;
                self.gate.check()?;
                let mut next = self.system.nes_config();
                next.ram_pattern = ram.to_pattern(self.desktop.power_on_ram_seed);
                self.reboot_with_config(next)
            }
            _ => Err(EventError::Unsupported),
        }
    }

    /// Apply the sprite-limit option to the running machine.
    fn sync_extra_sprites(&mut self) {
        let show = self
            .desktop
            .machine_altering_options
            .iter()
            .any(|key| key == NES_SPRITE_LIMIT_KEY);
        self.system.nes_show_extra_sprites(show);
    }

    fn reboot_with_config(&mut self, mut config: NesConfig) -> Result<(), EventError> {
        let Some(source) = &self.desktop.reboot else {
            return Err(EventError::Unsupported);
        };
        let mut fields = source.explicit_fields;
        if let Some(timing) = self.desktop.region_choice.to_timing() {
            fields.timing = Some(timing);
        }
        if let Some(profile) = self.desktop.console_choice.profile() {
            fields.console = Some(match profile {
                NesConsoleProfile::Nes001 | NesConsoleProfile::PalNes => Console::Nes,
                NesConsoleProfile::Nes101 => Console::Nes101,
                NesConsoleProfile::FamicomRf | NesConsoleProfile::Dendy => Console::Famicom,
                NesConsoleProfile::AvFamicom => Console::AvFamicom,
            });
        }
        let resolved =
            match loader::load(&source.rom_bytes, &fields).map_err(|_| EventError::Unsupported)? {
                Load::Cartridge(cart) => cart,
                Load::Other(_) => return Err(EventError::Unsupported),
            };
        let battery = self.saves.confirmed.as_deref();
        let recorded_tape = self.confirmed_tape_image();
        // Refuse rebooting from an ineligible cut or post-restore state if doing so
        // would discard a non-empty working tape without leaking partial samples.
        if recorded_tape.is_none()
            && self.system.nes_config().family_basic
            && let Some(current) = self.system.nes_tape_image()
            && current.packed().1 > 0
            && source.tape.as_ref() != Some(&current)
        {
            return Err(EventError::Refused);
        }
        let tape = recorded_tape.as_ref().or(source.tape.as_ref());
        config.family_basic = config.profile.has_famicom_expansion()
            && (config.family_basic || source.family_basic || tape.is_some());
        let system = System::nes_power_on_resolved(
            config,
            &resolved,
            NesBootMedia {
                patch_digests: &source.patch_digests,
                battery_ram: battery,
                tape: tape.filter(|_| config.profile.has_famicom_expansion()),
            },
            source.instance,
        )
        .map_err(|_| EventError::Unsupported)?;

        self.system = system;
        self.desktop.power_on_save = super::replay::power_on_save(&self.system);
        if let Some(source) = &mut self.desktop.reboot {
            source.loaded_fields = fields;
            if let Some(tape) = recorded_tape {
                source.tape = Some(tape);
            }
        }
        if let Some(probe) = self.faults.as_deref_mut() {
            *probe = NesFaultProbe::new(&self.system);
        }
        if !self.cheats.is_empty() {
            let _ = self.system.set_cheats(&self.cheats);
        }
        self.sync_extra_sprites();
        *self.states = super::state::States::new(&self.system);
        if let Some(debug) = &mut self.debugger {
            debug.timeline_change();
        }
        self.prefix.clear();
        self.retained.clear();
        self.invalidate_prediction();
        if let Some(history) = &mut self.rewind {
            history.restart(&self.system);
        }
        self.observed_field = false;
        self.opening = self.system.cut();
        self.confirmed_tape_cut = None;
        self.saves.reset_field(self.system.nes_battery_ram());
        self.desktop.sync_palette(config);
        self.desktop.clear_picture();
        self.desktop.sync_wram_mirror(&self.system);
        let desired_ports = self.desktop.active_ports;
        self.desktop.sync_ports(&self.system);
        self.plug_in(desired_ports);
        Ok(())
    }
    fn push_desktop_pad(
        &mut self,
        at: Option<Time>,
        port: u32,
        buttons: u16,
    ) -> Result<(), EventError> {
        // Famicom RF controller 2 microphone mapped to X (bit 9) on port 1.
        if port == 1 && self.system.nes_config().profile.has_pad2_mic() {
            // The microphone and the pad are one input: both go in or none.
            if self.system.nes_event_room() < 2 {
                return Err(EventError::Full);
            }
            let mic = (buttons & (1 << 9)) != 0;
            self.push_port_event(at, NesHostEvent::Microphone(mic))?;
        }
        let port_idx = usize::try_from(port).map_err(|_| EventError::Unsupported)?;
        let port_u8 = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
        if let Some(&dev) = self.desktop.active_ports.get(port_idx) {
            if matches!(dev, NES_POWER_PAD_B | NES_POWER_PAD_A) {
                return self.push_port_event(
                    at,
                    NesHostEvent::PowerPad {
                        port: port_u8,
                        contacts: buttons & 0x0fff,
                    },
                );
            }
            if port == 1 && matches!(dev, NES_FAMILY_TRAINER_B | NES_FAMILY_TRAINER_A) {
                return self.push_port_event(
                    at,
                    NesHostEvent::FamilyTrainer {
                        contacts: buttons & 0x0fff,
                    },
                );
            }
            if dev == NES_FOUR_SCORE {
                return self.push_port_event(
                    at,
                    NesHostEvent::FourScorePad {
                        socket: port_u8,
                        buttons: super::host::pad_bits(buttons),
                    },
                );
            }
        }
        Self::push_event(
            self,
            HostEvent {
                at,
                kind: HostEventKind::Pad { port, buttons },
            },
        )
    }

    fn push_desktop_gun(
        &mut self,
        at: Option<Time>,
        port: u32,
        secondary: bool,
        input: top_host_api::GunInput,
    ) -> Result<(), EventError> {
        if secondary || port > 1 {
            return Err(EventError::Unsupported);
        }
        let port_idx = usize::try_from(port).map_err(|_| EventError::Unsupported)?;
        let port_u8 = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
        if self.desktop.active_ports[port_idx] == NES_VAUS {
            let position = vaus_position_from_gun(input.x, self.desktop.crop_size().0);
            return self.push_port_event(
                at,
                NesHostEvent::Vaus {
                    port: port_u8,
                    position,
                    fire: (input.buttons & 1) != 0,
                },
            );
        }
        let crop = self.desktop.presentation.crop;
        let (x, y, offscreen) = if input.offscreen {
            (0, 0, true)
        } else {
            let px = input.x.saturating_add(u16::from(crop.left));
            let py = input.y.saturating_add(u16::from(crop.top));
            if px < ZAPPER_APERTURE_WIDTH && py < ZAPPER_APERTURE_HEIGHT {
                (
                    u8::try_from(px).unwrap_or(0),
                    u8::try_from(py).unwrap_or(0),
                    false,
                )
            } else {
                (0, 0, true)
            }
        };
        let trigger = if (input.buttons & 1) != 0 {
            ZapperTrigger::Half
        } else {
            ZapperTrigger::Released
        };
        self.push_port_event(
            at,
            NesHostEvent::Zapper {
                port: port_u8,
                x,
                y,
                offscreen,
                trigger,
            },
        )
    }

    fn push_desktop_mouse(
        &mut self,
        at: Option<Time>,
        port: u32,
        dx: i32,
        dy: i32,
        buttons: u8,
    ) -> Result<(), EventError> {
        let port_idx = usize::try_from(port).map_err(|_| EventError::Unsupported)?;
        if self.desktop.active_ports.get(port_idx) != Some(&NES_SNES_MOUSE) {
            return Err(EventError::Unsupported);
        }
        let core_port = if self.system.nes_config().profile == NesConsoleProfile::FamicomRf {
            2u8
        } else {
            u8::try_from(port).map_err(|_| EventError::Unsupported)?
        };
        let delta_x = i8::try_from(dx.clamp(-127, 127)).unwrap_or(0);
        let delta_y = i8::try_from(dy.saturating_neg().clamp(-127, 127)).unwrap_or(0);
        self.push_port_event(
            at,
            NesHostEvent::Mouse {
                port: core_port,
                dx: delta_x,
                dy: delta_y,
                buttons: buttons & 0x03,
            },
        )
    }
}

impl CoreSession for NesSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.desktop.info
    }

    fn caps(&self) -> &SessionCaps {
        &self.desktop.caps
    }

    fn av_info(&self) -> AvInfo {
        let fps = match self.system.nes_config().profile {
            NesConsoleProfile::Nes001
            | NesConsoleProfile::Nes101
            | NesConsoleProfile::FamicomRf
            | NesConsoleProfile::AvFamicom => NTSC_FPS,
            NesConsoleProfile::PalNes | NesConsoleProfile::Dendy => PAL_FPS,
        };
        AvInfo {
            width: self.desktop.width,
            height: self.desktop.height,
            max_width: if self.desktop.stereo == Nes3dView::SideBySide {
                NES_ACTIVE_WIDTH * 2
            } else {
                NES_ACTIVE_WIDTH
            },
            max_height: NES_ACTIVE_HEIGHT,
            aspect: self.desktop.aspect,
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
        self.system.nes_fds()?;
        Some(self)
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        if !matches!(ev.kind, HostEventKind::Option { .. })
            && self.gate.active_claim() == Some(IntegrityClaim::Verify)
        {
            return Err(EventError::Refused);
        }
        match ev.kind {
            HostEventKind::Option { key, value } => self.apply_option(&key, &value),
            HostEventKind::Pad { port, buttons } => self.push_desktop_pad(ev.at, port, buttons),
            HostEventKind::TapPad {
                socket, buttons, ..
            } => {
                if socket >= 4 {
                    return Err(EventError::Unsupported);
                }
                let mask = super::host::pad_bits(buttons);
                if self.desktop.active_ports[0] == NES_FOUR_SCORE {
                    self.push_port_event(
                        ev.at,
                        NesHostEvent::FourScorePad {
                            socket,
                            buttons: mask,
                        },
                    )
                } else if self.desktop.active_ports[1] == NES_HORI_4P {
                    self.push_port_event(
                        ev.at,
                        NesHostEvent::HoriPad {
                            socket,
                            buttons: mask,
                        },
                    )
                } else {
                    Err(EventError::Unsupported)
                }
            }
            HostEventKind::Paddle {
                port,
                position,
                fire,
            } => {
                let port_idx = usize::try_from(port).map_err(|_| EventError::Unsupported)?;
                if self.desktop.active_ports.get(port_idx) != Some(&NES_VAUS) {
                    return Err(EventError::Unsupported);
                }
                let port_u8 = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
                self.push_port_event(
                    ev.at,
                    NesHostEvent::Vaus {
                        port: port_u8,
                        position,
                        fire,
                    },
                )
            }
            HostEventKind::Mouse {
                port,
                dx,
                dy,
                buttons,
            } => self.push_desktop_mouse(ev.at, port, dx, dy, buttons),
            HostEventKind::Gun {
                port,
                secondary,
                input,
            } => self.push_desktop_gun(ev.at, port, secondary, input),
            HostEventKind::Reset(ResetKind::Soft)
            | HostEventKind::DiscEjected(_)
            | HostEventKind::DiscIndex(_) => Self::push_event(self, ev),
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let start = self.cut();
        // A field a debugger stopped in opened before this call.
        let opening = self.opening;
        let Ok(target) = super::horizon(&self.system) else {
            return RunOutcome::Stopped(stopped(start, start));
        };
        let observed_field = self.observed_field;
        self.observed_field |= ctl.phase != ExecutionPhase::Retained;
        let m2_before = self.system.m2_cycle();
        let core_scope = self
            .desktop
            .profiling
            .map(|hooks| hooks.scope(Stage::Scheduler));
        let observe_faults = ctl.phase == ExecutionPhase::Retained;
        let advanced = self.advance_reporting(target, observe_faults);
        if !observe_faults && self.cut() != start {
            self.invalidate_nes_faults(false);
        }
        if let Some(hooks) = self.desktop.profiling {
            hooks.work(
                Stage::Scheduler,
                self.system.m2_cycle().saturating_sub(m2_before),
            );
        }
        drop(core_scope);

        let Ok((aligned, stops)) = advanced else {
            let cut = self.cut();
            if cut == start {
                self.observed_field = observed_field;
            }
            return RunOutcome::Stopped(stopped(cut, target));
        };
        let end = self.cut();
        let reason = (!stops.is_empty()).then(|| StopReason {
            stops,
            step_pending: self.step_armed(),
            field_finalized: aligned,
            ..stopped(end, target)
        });
        if !aligned && let Some(reason) = reason {
            // The picture and sound of this field are not complete yet.
            self.desktop.sync_wram_mirror(&self.system);
            out.video = VideoOut::None;
            return RunOutcome::Stopped(reason);
        }
        self.desktop.field_index = self.desktop.field_index.wrapping_add(1);
        self.desktop.sync_wram_mirror(&self.system);

        if ctl.phase == ExecutionPhase::Retained
            && self.gate.active_claim().is_none()
            && let Some(depth) = self.run_ahead
            && self.predict(depth).is_err()
        {
            return RunOutcome::Stopped(stopped(end, target));
        }

        if ctl.audio
            && let Some((first, frames)) = self.nes_apu_tool_pcm()
            && !frames.is_empty()
        {
            out.audio.push(PcmBatch {
                first,
                rate: PCM_RATE,
                frames,
            });
        }

        self.present_frame(ctl.phase, ctl.video, opening, end, aligned);
        if ctl.video {
            out.video = self
                .desktop
                .frame()
                .map_or(VideoOut::None, VideoOut::Software);
        } else {
            out.video = VideoOut::None;
        }
        reason.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        let bytes = self.save_bytes(ctx)?;
        sink.write(&bytes)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)?;
        self.desktop.sync_wram_mirror(&self.system);
        Ok(())
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        <Self as CoreSession>::push_event(
            self,
            HostEvent {
                at: None,
                kind: HostEventKind::Reset(kind),
            },
        )
    }

    fn integrity(&self) -> IntegrityReport {
        let cfg = self.system.nes_config();
        let mut options = vec![
            (
                NES_REGION_KEY.into(),
                self.desktop.region_choice.as_str().into(),
            ),
            (
                NES_CONSOLE_KEY.into(),
                self.desktop.console_choice.as_str().into(),
            ),
            (
                NES_POWER_ON_RAM_KEY.into(),
                NesPowerOnRamChoice::from_pattern(cfg.ram_pattern)
                    .as_str()
                    .into(),
            ),
            (
                NES_PALETTE_KEY.into(),
                self.desktop.palette_mode.as_str().into(),
            ),
            (
                NES_OVERSCAN_CROP_KEY.into(),
                self.desktop.crop_preset.as_str().into(),
            ),
            (
                NES_NTSC_FILTER_KEY.into(),
                match self.desktop.presentation.filter {
                    NtscFilter::Off => "off",
                    NtscFilter::Composite => "composite",
                }
                .into(),
            ),
        ];
        let mut enhancements = Vec::new();
        if self.desktop.stereo != Nes3dView::Off {
            options.push((NES_3D_KEY.into(), self.desktop.stereo.key().into()));
            enhancements.push(EnhancementClass::FinalPresentation);
        }
        let non_stock_exp = cfg.expansion_routing != cfg.profile.default_expansion_routing();
        if non_stock_exp {
            options.push((
                NES_EXPANSION_AUDIO_MOD_KEY.into(),
                match cfg.expansion_routing {
                    ExpansionAudioRouting::Nes001ExpAudioMod => "nes001-mod",
                    ExpansionAudioRouting::AdapterPassthrough => "adapter-passthrough",
                    _ => "custom",
                }
                .into(),
            ));
        }
        for opt in &self.desktop.machine_altering_options {
            options.push((opt.clone(), "on".into()));
        }
        if non_stock_exp
            || cfg.nrom_prg_ram != NromPrgRamPolicy::HeaderOnly
            || self.desktop.conflicting_board_override
            || !self.desktop.machine_altering_options.is_empty()
        {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        IntegrityReport {
            options,
            hacks: Vec::new(),
            enhancements,
        }
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        Self::take_guest_diagnostics(self)
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.probe_admitted().then_some(self as &mut dyn Probe)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for NesSession {
    fn categories(&self) -> &[OptionCategory] {
        &self.desktop.option_categories
    }

    fn schema(&self) -> &[OptionDef] {
        &self.desktop.option_defs
    }

    fn value(&self, key: &str) -> Option<&str> {
        let cfg = self.system.nes_config();
        match key {
            NES_3D_KEY => Some(self.desktop.stereo.key()),
            NES_REGION_KEY => Some(self.desktop.region_choice.as_str()),
            NES_CONSOLE_KEY => Some(self.desktop.console_choice.as_str()),
            NES_POWER_ON_RAM_KEY => {
                Some(NesPowerOnRamChoice::from_pattern(cfg.ram_pattern).as_str())
            }
            NES_PALETTE_KEY => Some(self.desktop.palette_mode.as_str()),
            NES_OVERSCAN_CROP_KEY => Some(self.desktop.crop_preset.as_str()),
            NES_NTSC_FILTER_KEY => Some(match self.desktop.presentation.filter {
                NtscFilter::Off => "off",
                NtscFilter::Composite => "composite",
            }),
            NES_ASPECT_KEY => Some(match self.desktop.presentation.aspect {
                NesAspectMode::NativePar => "native",
                NesAspectMode::Pal11By8 => "pal-11-8",
                NesAspectMode::Square => "square",
            }),
            NES_RUN_AHEAD_KEY => Some(match self.run_ahead.map(NonZeroU8::get) {
                None => "0",
                Some(1) => "1",
                Some(_) => "2",
            }),
            NES_PORT1_KEY => Some(nes_port_device_key(self.desktop.active_ports[0])),
            NES_PORT2_KEY => Some(nes_port_device_key(self.desktop.active_ports[1])),
            NES_EXPANSION_AUDIO_MOD_KEY => Some(match cfg.expansion_routing {
                ExpansionAudioRouting::Nes001ExpAudioMod => "nes001-mod",
                ExpansionAudioRouting::AdapterPassthrough => "adapter-passthrough",
                _ => "off",
            }),
            NES_SPRITE_LIMIT_KEY => Some(
                if self
                    .desktop
                    .machine_altering_options
                    .iter()
                    .any(|item| item == key)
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

impl PortSet for NesSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        match port {
            0 => &self.desktop.port1_devices,
            1 => &self.desktop.port2_devices,
            _ => &[],
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        usize::try_from(port)
            .ok()
            .and_then(|idx| self.desktop.active_ports.get(idx).copied())
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let port = usize::try_from(port).map_err(|_| ControlError::Unsupported)?;
        self.set_port_device(port, device, None)
    }
}

impl MediaControl for NesSession {
    fn ejected(&self) -> bool {
        self.system
            .nes_fds_effective_status()
            .is_some_and(|(_, _, inserted)| !inserted)
    }

    fn image_count(&self) -> u32 {
        self.system
            .nes_fds_effective_status()
            .map_or(0, |(count, _, _)| count)
    }

    fn image_index(&self) -> u32 {
        self.system
            .nes_fds_effective_status()
            .map_or(0, |(_, side, _)| u32::from(side))
    }

    fn set_ejected(&mut self, ejected: bool) -> Result<(), ControlError> {
        if self.image_count() == 0 {
            return Err(ControlError::Unsupported);
        }
        CoreSession::push_event(
            self,
            HostEvent {
                at: None,
                kind: HostEventKind::DiscEjected(ejected),
            },
        )
        .map_err(|_| ControlError::Refused)
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        if self.image_count() == 0 {
            return Err(ControlError::Unsupported);
        }
        if index >= self.image_count() {
            return Err(ControlError::Invalid);
        }
        CoreSession::push_event(
            self,
            HostEvent {
                at: None,
                kind: HostEventKind::DiscIndex(index),
            },
        )
        .map_err(|_| ControlError::Refused)
    }
}

impl MemoryMap for NesSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const WRAM: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"WRAM")),
            start: 0x0000,
            len: 0x0800,
            read_only: true,
            big_endian: false,
        };
        const SRAM: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"SRAM")),
            start: 0x6000,
            len: 0x2000,
            read_only: true,
            big_endian: false,
        };
        &[WRAM, SRAM]
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        match region {
            0 => Some(&self.desktop.wram_mirror),
            1 => self.system.nes_battery_ram(),
            _ => None,
        }
    }
}

/// Option schema exposed by [`NesSession`] and desktop NES / Famicom settings.
#[must_use]
#[allow(clippy::too_many_lines)] // Complete NES / Famicom option schema table.
pub fn nes_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let categories = vec![
        OptionCategory {
            key: "general".into(),
            label: "General".into(),
            description: "Console model, timing region, power-on RAM policy, and run-ahead.".into(),
        },
        OptionCategory {
            key: "video".into(),
            label: "Video".into(),
            description: "Palette, overscan crop, NTSC composite filter, and pixel aspect ratio."
                .into(),
        },
        OptionCategory {
            key: "controls".into(),
            label: "Controls".into(),
            description: "Controller ports and Famicom expansion peripherals.".into(),
        },
        OptionCategory {
            key: "hacks".into(),
            label: "Hardware mods".into(),
            description: "Non-stock NES modifications (refused under integrity claims).".into(),
        },
    ];
    let defs = vec![
        OptionDef {
            key: NES_REGION_KEY.into(),
            label: "Region".into(),
            description: "Console clock and TV standard (NTSC, PAL, or Dendy).".into(),
            category: Some("general".into()),
            values: vec![
                OptionValue {
                    key: "auto".into(),
                    label: "Auto (from cartridge)".into(),
                },
                OptionValue {
                    key: "ntsc".into(),
                    label: "NTSC (60.1 Hz)".into(),
                },
                OptionValue {
                    key: "pal".into(),
                    label: "PAL (50.0 Hz)".into(),
                },
                OptionValue {
                    key: "dendy".into(),
                    label: "Dendy (50.0 Hz)".into(),
                },
            ],
            default: "auto".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: NES_CONSOLE_KEY.into(),
            label: "Console model".into(),
            description: "Physical NES / Famicom / Dendy console wiring and reset behaviour."
                .into(),
            category: Some("general".into()),
            values: vec![
                OptionValue {
                    key: "auto".into(),
                    label: "Auto (from cartridge)".into(),
                },
                OptionValue {
                    key: "nes-001".into(),
                    label: "NES-001 (Front-loader)".into(),
                },
                OptionValue {
                    key: "nes-101".into(),
                    label: "NES-101 (Top-loader)".into(),
                },
                OptionValue {
                    key: "famicom".into(),
                    label: "Famicom (HVC-001)".into(),
                },
                OptionValue {
                    key: "av-famicom".into(),
                    label: "AV Famicom (HVC-101)".into(),
                },
                OptionValue {
                    key: "pal-nes".into(),
                    label: "PAL NES".into(),
                },
                OptionValue {
                    key: "dendy".into(),
                    label: "Dendy".into(),
                },
            ],
            default: "auto".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: NES_POWER_ON_RAM_KEY.into(),
            label: "Power-on RAM".into(),
            description: "Deterministic WRAM fill pattern applied at cold boot.".into(),
            category: Some("general".into()),
            values: vec![
                OptionValue {
                    key: "zero".into(),
                    label: "All zero ($00)".into(),
                },
                OptionValue {
                    key: "all-ff".into(),
                    label: "All ones ($FF)".into(),
                },
                OptionValue {
                    key: "alternating".into(),
                    label: "Alternating 4-byte ($00/$FF)".into(),
                },
                OptionValue {
                    key: "seeded".into(),
                    label: "Deterministic seeded".into(),
                },
            ],
            default: "zero".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: NES_RUN_AHEAD_KEY.into(),
            label: "Run-ahead".into(),
            description:
                "Predict fields ahead to reduce input latency (suspended under integrity claims)."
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
        OptionDef {
            key: NES_PALETTE_KEY.into(),
            label: "Palette".into(),
            description: "Built-in signal-synthesized palette or imported .pal file.".into(),
            category: Some("video".into()),
            values: vec![
                OptionValue {
                    key: "auto".into(),
                    label: "Auto (from TV standard)".into(),
                },
                OptionValue {
                    key: "ntsc-v1".into(),
                    label: "NTSC V1 (RP2C02G)".into(),
                },
                OptionValue {
                    key: "pal-v1".into(),
                    label: "PAL V1 (RP2C07)".into(),
                },
                OptionValue {
                    key: "custom".into(),
                    label: "Custom (.pal file)".into(),
                },
            ],
            default: "auto".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: NES_OVERSCAN_CROP_KEY.into(),
            label: "Overscan crop".into(),
            description: "Trim hidden overscan borders (default 8 lines top and bottom).".into(),
            category: Some("video".into()),
            values: vec![
                OptionValue {
                    key: "ntsc-8".into(),
                    label: "8 lines top & bottom (256×224)".into(),
                },
                OptionValue {
                    key: "off".into(),
                    label: "Full active picture (256×240)".into(),
                },
                OptionValue {
                    key: "all-8".into(),
                    label: "8 px all sides (240×224)".into(),
                },
            ],
            default: "ntsc-8".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: NES_3D_KEY.into(),
            label: "Famicom 3D System".into(),
            description: "Combine alternating left and right shutter pictures.".into(),
            category: Some("video".into()),
            values: Nes3dView::VALUES
                .into_iter()
                .map(|(_, key, label)| OptionValue { key: key.into(), label: label.into() })
                .collect(),
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: NES_NTSC_FILTER_KEY.into(),
            label: "NTSC composite filter".into(),
            description: "Integer composite signal demodulation with dot crawl and colour bleed."
                .into(),
            category: Some("video".into()),
            values: vec![
                OptionValue {
                    key: "off".into(),
                    label: "Off".into(),
                },
                OptionValue {
                    key: "composite".into(),
                    label: "Composite".into(),
                },
            ],
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: NES_ASPECT_KEY.into(),
            label: "Pixel aspect ratio".into(),
            description: "Display pixel aspect ratio (8:7 NTSC, Rec. 601 PAL, or square).".into(),
            category: Some("video".into()),
            values: vec![
                OptionValue {
                    key: "native".into(),
                    label: "Native (8:7 NTSC / Rec. 601 PAL)".into(),
                },
                OptionValue {
                    key: "pal-11-8".into(),
                    label: "11:8 (PAL preset)".into(),
                },
                OptionValue {
                    key: "square".into(),
                    label: "1:1 (Square pixels)".into(),
                },
            ],
            default: "native".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: NES_PORT1_KEY.into(),
            label: "Controller Port 1".into(),
            description:
                "Peripheral attached to controller port 1 (Zapper, Vaus, Power Pad, Four Score, or SNES Mouse)."
                    .into(),
            category: Some("controls".into()),
            values: vec![
                OptionValue {
                    key: "pad".into(),
                    label: "NES / Famicom Controller".into(),
                },
                OptionValue {
                    key: "zapper".into(),
                    label: "Zapper".into(),
                },
                OptionValue {
                    key: "four-score".into(),
                    label: "Four Score (4P)".into(),
                },
                OptionValue {
                    key: "vaus".into(),
                    label: "Arkanoid Vaus".into(),
                },
                OptionValue {
                    key: "power-pad-b".into(),
                    label: "Power Pad (Side B)".into(),
                },
                OptionValue {
                    key: "power-pad-a".into(),
                    label: "Power Pad (Side A)".into(),
                },
                OptionValue {
                    key: "snes-mouse".into(),
                    label: "SNES Mouse".into(),
                },
            ],
            default: "pad".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: NES_PORT2_KEY.into(),
            label: "Controller Port 2".into(),
            description:
                "Peripheral attached to controller port 2 (or Famicom DA-15 expansion port)."
                    .into(),
            category: Some("controls".into()),
            values: vec![
                OptionValue {
                    key: "pad".into(),
                    label: "NES / Famicom Controller".into(),
                },
                OptionValue {
                    key: "zapper".into(),
                    label: "Zapper".into(),
                },
                OptionValue {
                    key: "four-score".into(),
                    label: "Four Score (4P)".into(),
                },
                OptionValue {
                    key: "hori-4p".into(),
                    label: "Hori 4 Players Adapter".into(),
                },
                OptionValue {
                    key: "vaus".into(),
                    label: "Arkanoid Vaus".into(),
                },
                OptionValue {
                    key: "power-pad-b".into(),
                    label: "Power Pad (Side B)".into(),
                },
                OptionValue {
                    key: "power-pad-a".into(),
                    label: "Power Pad (Side A)".into(),
                },
                OptionValue {
                    key: "family-trainer-b".into(),
                    label: "Family Trainer (Side B)".into(),
                },
                OptionValue {
                    key: "family-trainer-a".into(),
                    label: "Family Trainer (Side A)".into(),
                },
                OptionValue {
                    key: "snes-mouse".into(),
                    label: "SNES Mouse".into(),
                },
            ],
            default: "pad".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: NES_EXPANSION_AUDIO_MOD_KEY.into(),
            label: "NES-001 expansion audio mod".into(),
            description:
                "Route cartridge expansion audio on a hardware-modified NES-001 (refused under integrity claims)."
                    .into(),
            category: Some("hacks".into()),
            values: vec![
                OptionValue {
                    key: "off".into(),
                    label: "Stock console wiring".into(),
                },
                OptionValue {
                    key: "nes001-mod".into(),
                    label: "NES-001 EXP6 audio mod".into(),
                },
                OptionValue {
                    key: "adapter-passthrough".into(),
                    label: "Adapter audio passthrough".into(),
                },
            ],
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::MachineAltering),
        },
        OptionDef {
            key: NES_SPRITE_LIMIT_KEY.into(),
            label: "Show more than 8 sprites per line".into(),
            description:
                "Draw the sprites the console drops, which reduces flicker (refused under integrity claims)."
                    .into(),
            category: Some("hacks".into()),
            values: vec![
                OptionValue {
                    key: "off".into(),
                    label: "Off".into(),
                },
                OptionValue {
                    key: "on".into(),
                    label: "On".into(),
                },
            ],
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::MachineAltering),
        },
    ];
    (categories, defs)
}

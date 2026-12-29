// SPDX-License-Identifier: MPL-2.0
mod audio;

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    Accessory, Attachment, Board, CdBios, CdLoadError, CdRegion, CdToc, HackId, InputEvent, Md,
    MdCd, MdLoadError, MdOptions, Mode1Config, PbcHost, PbcLoadError, PbcMedia, PortId, System,
    VideoHackDefaults, VideoHacks, WordRamProfile,
    cartridge::{Board as CartBoard, Format, sms},
    sms::SmsExt,
};

use crate::board_choice::{BOARD_CHOICES, BoardChoice, board_choice, select_board};
use top_host_api::{
    ControlError, EnhancementClass, EventError, IntegrityReport, OptionCategory, OptionDef,
    OptionSet, OptionValue, PortDevice, PortSet,
};

use crate::{
    DacProfile, MEASURED, NativeSession, PLACEHOLDER,
    md::md_port,
    video::stereo::{Anaglyph, Colour, EyeOrder},
};

/// Shared presentation option for a pair of linked handhelds.
pub(crate) fn pair_audio_focus(key: &str) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: "Audio focus".into(),
        description: "Choose the seat heard through the stereo output.".into(),
        category: None,
        values: [("a", "Seat A"), ("b", "Seat B")]
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .into(),
        default: "a".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
    }
}

// The settings labels are short; the status bar uses the registry titles.
const HACKS: [(HackId, &str, &str, &str); 15] = [
    (HackId::H32Phase, "HACK-0001", "H32 phase", "H32 slot phase"),
    (HackId::NtscV30, "HACK-0002", "NTSC V30", "NTSC V30 picture"),
    (
        HackId::FirstBlankSchedule,
        "HACK-0003",
        "First blank schedule",
        "First blank line schedule",
    ),
    (
        HackId::DisplayTransition,
        "HACK-0004",
        "Display transition",
        "Mid-line display transition",
    ),
    (
        HackId::LineZeroPrefetch,
        "HACK-0005",
        "Line-zero prefetch",
        "Line zero sprite prefetch",
    ),
    (
        HackId::OddSatWrite,
        "HACK-0006",
        "Odd sprite-table write",
        "Odd sprite cache write",
    ),
    (
        HackId::H32SpriteMask,
        "HACK-0007",
        "H32 sprite mask",
        "H32 sprite masking",
    ),
    (
        HackId::WindowSliver,
        "HACK-0008",
        "Window sliver",
        "Fine-scroll window sliver",
    ),
    (
        HackId::DebugForcing,
        "HACK-0009",
        "VDP debug forcing",
        "MD1 debug layer forcing",
    ),
    (
        HackId::SvpCartridgeBoot,
        "HACK-0010",
        "SVP cartridge boot",
        "SVP cartridge boot without internal ROM",
    ),
    (
        HackId::DebugUnresolved,
        "HACK-0011",
        "Unresolved VDP debug bits",
        "Omit unresolved VDP debug-register-0 effects",
    ),
    (
        HackId::PbcMode4SlotPhase,
        "HACK-0012",
        "PBC Mode 4 slots",
        "MD Mode 4 PBC slot phase",
    ),
    (
        HackId::NativeMode4Timing,
        "HACK-0013",
        "Native Mode 4 timing",
        "Native MD Mode 4 timing",
    ),
    (
        HackId::SvpClockMultiplier,
        SVP_CLOCK_KEY,
        "SVP clock multiplier",
        "SVP clock multiplier",
    ),
    (
        HackId::XbandOffline,
        "HACK-0022",
        "XBAND offline modem",
        "XBAND disconnected modem status",
    ),
];

const MARS_HACKS: [(HackId, &str, &str, &str); 1] = [(
    HackId::X32FastCartridgeRom,
    X32_FAST_CARTRIDGE_ROM_KEY,
    "Fast cartridge ROM access (homebrew)",
    "32X fast cartridge ROM access",
)];

const SC_HACKS: [(HackId, &str, &str); 1] = [(
    HackId::ScBusRead,
    "HACK-0017",
    "SC-3000 floating and overlapping I/O reads",
)];

const NGCD_HACKS: [(HackId, &str, &str); 4] = [
    (
        HackId::NgcdAtomicDma,
        "HACK-0023",
        "Neo Geo CD atomic DMA and provisional bus cost",
    ),
    (
        HackId::NgcdImmediateVram,
        "HACK-0024",
        "Neo Geo CD immediate VRAM port access",
    ),
    (
        HackId::NgcdPaletteByteLane,
        "HACK-0025",
        "Neo Geo CD palette byte-write lane",
    ),
    (
        HackId::NgcdProtectionBypass,
        "HACK-0026",
        "Neo Geo CD copy-protection compatibility bypass",
    ),
];

/// IDs and titles in registry order for a bitset from a native device.
pub fn fired_video_hack_titles(
    bits: impl Into<u32>,
) -> impl Iterator<Item = (&'static str, &'static str)> {
    let bits = bits.into();
    HACKS
        .iter()
        .chain(&MARS_HACKS)
        .map(|&(hack, key, _, title)| (hack, key, title))
        .chain(SC_HACKS)
        .chain(NGCD_HACKS)
        .filter_map(move |(hack, key, title)| {
            let bit = VideoHacks::STRICT.with(hack, true).bits();
            (bits & bit != 0).then_some((key, title))
        })
}
pub use top_host_api::{MD_M68K_CLOCK_KEY, SVP_CLOCK_KEY, X32_FAST_CARTRIDGE_ROM_KEY};
const SVP_CLOCK_VALUES: &[(&str, &str)] = &[
    ("1", "1× (hardware)"),
    ("1.5", "1.5×"),
    ("2", "2×"),
    ("3", "3×"),
    ("4", "4×"),
];

/// Shared desktop/libretro definition for the SVP-only enhancement.
#[must_use]
pub fn svp_clock_option() -> OptionDef {
    OptionDef {
        description: "Runs the SVP chip faster than real hardware. It can raise the frame rate of 3-D scenes when the SVP is the bottleneck. Not accurate; may break timing-sensitive code. 1× matches hardware.".into(),
        enhancement: Some(EnhancementClass::MachineAltering),
        ..option(SVP_CLOCK_KEY, "SVP clock multiplier", "hacks", SVP_CLOCK_VALUES, 0)
    }
}

const MD_M68K_CLOCK_VALUES: &[(&str, &str)] =
    &[("100", "100% (hardware)"), ("150", "150%"), ("200", "200%")];
const MAIN_CLOCKS: [top_core::MainClock; 3] = [
    top_core::MainClock::Stock,
    top_core::MainClock::OneAndHalf,
    top_core::MainClock::Double,
];

/// The Mega Drive 68000 clock multiplier, for portable registration.
#[must_use]
pub fn md_m68k_clock_option() -> OptionDef {
    OptionDef {
        description: "Runs the Mega Drive's main processor faster than real hardware. It can remove slowdown in busy scenes. Video and sound keep their real speed. Not accurate; some games may misbehave. Mega Drive cartridges only: no effect with Strict video or on Mega CD and 32X games.".into(),
        enhancement: Some(EnhancementClass::MachineAltering),
        ..option(
            MD_M68K_CLOCK_KEY,
            "68000 clock multiplier",
            "general",
            MD_M68K_CLOCK_VALUES,
            0,
        )
    }
}

fn svp_clock(key: &str) -> top_core::SvpClockMultiplier {
    use top_core::SvpClockMultiplier;
    match key {
        "1.5" => SvpClockMultiplier::OneAndHalf,
        "2" => SvpClockMultiplier::Double,
        "3" => SvpClockMultiplier::Triple,
        "4" => SvpClockMultiplier::Quadruple,
        _ => SvpClockMultiplier::Hardware,
    }
}

fn svp_clock_key(clock: top_core::SvpClockMultiplier) -> &'static str {
    use top_core::SvpClockMultiplier;
    match clock {
        SvpClockMultiplier::Hardware => "1",
        SvpClockMultiplier::OneAndHalf => "1.5",
        SvpClockMultiplier::Double => "2",
        SvpClockMultiplier::Triple => "3",
        SvpClockMultiplier::Quadruple => "4",
    }
}

const TOGGLE: &[(&str, &str)] = &[("off", "Off"), ("on", "On")];
const PADS: &[(&str, &str)] = &[
    ("none", "Unplugged"),
    ("3", "3-button pad"),
    ("6", "6-button pad"),
    ("sega-mouse", "Sega Mouse (2 buttons)"),
    ("mega-mouse", "Mega Mouse (4 buttons)"),
    ("saturn-keyboard", "Saturn keyboard (via adapter)"),
    ("team-player", "Team Player (4 pads)"),
    ("ten-key", "Mega Anser Ten Key Pad"),
    ("ps2-low", "PS/2 keyboard (D0/D1 adapter)"),
    ("ps2-high", "PS/2 keyboard (D2/D3 adapter)"),
    ("activator", "Activator"),
];
pub(crate) const RUN_AHEAD_KEY: &str = "run_ahead";
// ADR-0003 §11 requires a p99 fit on both reference hosts.
const RUN_AHEAD_VALUES: &[(&str, &str)] = &[("0", "Off")];
pub const X32CD_PROFILE_KEY: &str = "32xcd_profile";
pub const INTERLACE_KEY: &str = "md_interlace";
pub const APERTURE_KEY: &str = "md_aperture";
/// The console's region: automatic, or one of the three with a Mega-CD.
/// The portable and converter schemas keep it as a video standard.
pub const MD_REGION_KEY: &str = "md_region";
/// The domestic or export strap, when it does not follow the region.
pub const MD_BOARD_KEY: &str = "md_board";
/// The television of an export Master System.
pub const SMS_TV_KEY: &str = "sms_tv";
pub const TMSS_KEY: &str = "md_tmss";
pub const PAD_KEYS: [&str; 2] = ["md_pad_1", "md_pad_2"];
/// Resolution of Mega CD graphics operations (ADR-0005 §8.2).
pub const MCD_RESOLUTION_KEY: &str = "mcd_internal_resolution";
pub(crate) const DAC_PROFILE_KEY: &str = "dac_profile";
const DAC_PROFILES: [(DacProfile, &str); 2] = [
    (MEASURED, "Measured (stock Mega Drive colours)"),
    (PLACEHOLDER, "Placeholder (black output)"),
];
const PORT_TWO: &[(&str, &str)] = &[
    ("none", "Unplugged"),
    ("3", "Gamepad (3-button)"),
    ("6", "Gamepad (6-button)"),
    ("sega-mouse", "Sega Mouse (2 buttons)"),
    ("mega-mouse", "Mega Mouse (4 buttons)"),
    ("saturn-keyboard", "Saturn keyboard (via adapter)"),
    ("team-player", "Team Player (4 pads)"),
    ("ten-key", "Mega Anser Ten Key Pad"),
    ("ps2-low", "PS/2 keyboard (D0/D1 adapter)"),
    ("ps2-high", "PS/2 keyboard (D2/D3 adapter)"),
    ("activator", "Activator"),
    ("menacer", "Menacer"),
    ("justifier", "Justifier (1 gun)"),
    ("justifiers", "Justifier (2 guns)"),
    ("ea-tap", "EA 4 Way Play (uses both ports)"),
    ("xband-keyboard", "XBAND keyboard"),
];
pub const GUN_CROSSHAIR_KEY: &str = "md_gun_crosshair";
pub const GUN_SHOT_MARKER_KEY: &str = "md_gun_shot_marker";
/// Libretro device subclasses. Plain MOUSE selects Sega Mouse; KEYBOARD selects Saturn.
pub const MD_SEGA_MOUSE: u32 = 2;
pub const MD_MEGA_MOUSE: u32 = 258;
pub const MD_SATURN_KEYBOARD: u32 = 3;
pub const MD_PS2_LOW: u32 = 515;
pub const MD_PS2_HIGH: u32 = 771;
pub const MD_XBAND_KEYBOARD: u32 = 1027;

#[must_use]
pub const fn md_keyboard_device(device: u32) -> bool {
    matches!(
        device,
        MD_SATURN_KEYBOARD | MD_PS2_LOW | MD_PS2_HIGH | MD_XBAND_KEYBOARD
    )
}

pub const MD_TEN_KEY: u32 = 259;
pub const MD_TEAM_PLAYER: u32 = 769;
pub const MD_EA_TAP: u32 = 1025;
pub const MD_ACTIVATOR: u32 = 1281;
const DEVICE_IDS: [u32; 16] = [
    0,
    257,
    513,
    MD_SEGA_MOUSE,
    MD_MEGA_MOUSE,
    MD_SATURN_KEYBOARD,
    MD_TEAM_PLAYER,
    MD_TEN_KEY,
    MD_PS2_LOW,
    MD_PS2_HIGH,
    MD_ACTIVATOR,
    260,
    516,
    772,
    MD_EA_TAP,
    MD_XBAND_KEYBOARD,
];
const ACCESSORIES: [Accessory; 16] = [
    Accessory::Empty,
    Accessory::Pad3,
    Accessory::Pad6,
    Accessory::SegaMouse,
    Accessory::MegaMouse,
    Accessory::SaturnKeyboard,
    Accessory::TeamPlayer,
    Accessory::TenKey,
    Accessory::Ps2Low,
    Accessory::Ps2High,
    Accessory::Activator,
    Accessory::Menacer,
    Accessory::Justifier,
    Accessory::Justifier,
    Accessory::Empty, // EA 4 Way Play is a two-port bus attachment.
    Accessory::XbandKeyboard,
];

/// Frontend device ID of the two-button Master System pad in a converter
/// socket. The three-button pad keeps its Mega Drive ID.
pub const PBC_SMS_PAD: u32 = 1537;
const PBC_PADS: &[(&str, &str)] = &[
    ("sms", "Master System controller (2-button)"),
    ("md3", "Mega Drive controller (3-button)"),
];
const PBC_PAD_KINDS: [Accessory; 2] = [Accessory::SmsPad, Accessory::Pad3];
const PBC_PAD_DEVICES: [u32; 2] = [PBC_SMS_PAD, DEVICE_IDS[1]];

/// The converter's pad choice. Both sockets take the same pad, and the swap
/// is a recorded attachment event at the session cut, never a relaunch.
fn converter_pad_option() -> OptionDef {
    OptionDef {
        takes_effect_on_load: false,
        ..option(
            PbcLaunch::PAD,
            "Power Base Converter controller",
            "general",
            PBC_PADS,
            0,
        )
    }
}

/// MD configuration for the next load, including the schema exposed to hosts.
#[derive(Clone)]
pub struct MdSettings {
    board: Board,
    enhanced_mix: bool,
    machine: MdOptions,
    categories: Vec<OptionCategory>,
    schema: Vec<OptionDef>,
    selected: Vec<usize>,
    active: Vec<usize>,
    devices: Vec<PortDevice>,
    /// The player's board for this cartridge (Q94). Not a schema option:
    /// it belongs to one game, never to the global settings.
    cartridge: &'static BoardChoice,
    /// The region the host read from the game, for the automatic choice.
    detected: Option<CdRegion>,
}

/// Which hosts a schema serves; they differ in how they name the region.
#[derive(Clone, Copy, PartialEq)]
enum Schema {
    /// The desktop: region, with automatic detection.
    Native,
    /// The libretro core: video standard and board, as published.
    Portable,
    /// A Power Base Converter session.
    Converter,
}

impl Default for MdSettings {
    fn default() -> Self {
        Self::new(Board::EARLY_NTSC, MdOptions::default())
    }
}

/// Prepared cartridge, resident disc and firmware for a physical Mode 1 launch.
pub struct Mode1Content<'a> {
    pub bytes: &'a [u8],
    pub format: Format,
    pub tmss: Box<[u8]>,
    pub irom: &'a [u8],
    pub bios: CdBios,
    pub toc: CdToc,
    pub instance: NonZeroU64,
    pub save: Option<&'a [u8]>,
}

/// Prepared media and firmware for a 32X cartridge boot with Mega CD attached.
pub struct X32CdMode1Content<'a> {
    pub bytes: &'a [u8],
    pub tmss: Box<[u8]>,
    pub firmware: top_core::S32xCdFirmware,
    pub discs: Vec<CdToc>,
    pub inserted: Option<u32>,
    pub instance: NonZeroU64,
    pub save: Option<&'a [u8]>,
}

/// Explicit `MegaSD` firmware identity; never inferred from cartridge bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MegaSdFirmware {
    V103,
    #[default]
    V104,
}
impl MegaSdFirmware {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::V103 => "1.03",
            Self::V104 => "1.04",
        }
    }
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::V103 => 3,
            Self::V104 => 4,
        }
    }
}
/// Prepared media for a 32X CD system with a Mega `EverDrive` PRO.
pub struct ProCdContent<'a> {
    pub image: Option<crate::Image>,
    pub tmss: Box<[u8]>,
    pub firmware: top_core::S32xCdFirmware,
    pub discs: Vec<top_core::CdToc>,
    pub inserted: Option<u32>,
    pub board: top_core::ProMount,
    pub battery: Option<&'a [u8]>,
}

/// Prepared MD+ resident media, bound to this explicit cartridge profile.
pub struct MegaSdContent<'a> {
    pub bytes: &'a [u8],
    pub format: Format,
    pub tmss: Box<[u8]>,
    pub toc: CdToc,
    pub tracks: &'a [top_core::cartridge::megasd::Track],
    pub pack_fingerprint: [u8; 32],
    pub firmware: MegaSdFirmware,
    pub instance: NonZeroU64,
    pub save: Option<&'a [u8]>,
}

/// Cold-load selections for the original Power Base Converter.
#[derive(Clone, Copy, Debug)]
pub struct PbcLaunch {
    host: PbcHost,
    card: bool,
    md_pad: bool,
}

impl PbcLaunch {
    pub const HOST: &str = "pbc_host";
    pub const SLOT: &str = "pbc_slot";
    pub const PAD: &str = "pbc_pad";
    pub const PICTURE_TIMING: &str = top_core::PBC_VIDEO_ACCURACY;

    #[must_use]
    pub fn options() -> [OptionDef; 3] {
        [
            option(
                Self::HOST,
                "Power Base Converter host",
                "general",
                &[("md1", "Mega Drive Model 1"), ("md2", "Mega Drive Model 2")],
                0,
            ),
            option(
                Self::SLOT,
                "Power Base Converter media slot",
                "general",
                &[("cartridge", "Cartridge"), ("card", "Sega Card")],
                0,
            ),
            converter_pad_option(),
        ]
    }

    /// # Errors
    /// Refuses unsupported consoles, media and controllers.
    pub fn resolve(
        host: Option<&str>,
        slot: Option<&str>,
        pad: Option<&str>,
    ) -> Result<Self, &'static str> {
        let host = match host.unwrap_or("md1") {
            "md1" => PbcHost::Md1,
            "md2" => PbcHost::Md2,
            "genesis3" => {
                return Err("The Genesis 3 cannot use the original Power Base Converter.");
            }
            "nomad" => return Err("The Nomad cannot use the original Power Base Converter."),
            _ => {
                return Err(
                    "The original Power Base Converter requires a Mega Drive Model 1 or Model 2 without a CD or 32X attachment.",
                );
            }
        };
        let card = match slot.unwrap_or("cartridge") {
            "cartridge" => false,
            "card" => true,
            _ => return Err("Choose one cartridge or Sega Card for the Power Base Converter."),
        };
        let md_pad = match pad.unwrap_or("sms") {
            "sms" => false,
            "md3" => true,
            _ => {
                return Err(
                    "Choose a two-button Master System controller or a three-button Mega Drive controller.",
                );
            }
        };
        Ok(Self { host, card, md_pad })
    }

    #[must_use]
    pub const fn host_label(self) -> &'static str {
        match self.host {
            PbcHost::Md1 => "Mega Drive Model 1",
            PbcHost::Md2 => "Mega Drive Model 2",
        }
    }

    #[must_use]
    pub const fn is_card(self) -> bool {
        self.card
    }

    #[must_use]
    pub const fn slot_label(self) -> &'static str {
        if self.card { "Sega Card" } else { "Cartridge" }
    }

    /// # Errors
    /// Refuses an invalid cartridge or state layout.
    pub fn load(
        self,
        settings: &MdSettings,
        payload: Box<[u8]>,
        board: sms::BoardChoice,
        instance: NonZeroU64,
    ) -> Result<NativeSession<Md>, PbcLoadError> {
        let media = if self.card {
            PbcMedia::card(payload)
        } else {
            let board = board
                .for_system(sms::System::MasterSystem)
                .select(payload.len() as u64)
                .board;
            PbcMedia::cartridge(payload, board)
        };
        settings.load_pbc(self.host, self.md_pad, media, instance)
    }
}

/// Independent battery images for the two cartridges in an XBAND launch.
#[derive(Clone, Copy, Default)]
pub struct XbandSaveImages<'a> {
    pub modem: Option<&'a [u8]>,
    pub game: Option<&'a [u8]>,
}

impl MdSettings {
    #[must_use]
    pub fn new(board: Board, machine: MdOptions) -> Self {
        let mut settings = Self::shared(board, machine, Schema::Native);
        settings.add_run_ahead();
        settings.add_mcd_resolution();
        settings
    }

    /// Extend the configured MD options for an attached cartridge adapter.
    pub fn add_s32x_hacks(&mut self) {
        for (hack, key, label, _) in MARS_HACKS {
            if self.index(key).is_some() {
                continue;
            }
            let mut def = option(key, label, "general", TOGGLE, 0);
            def.description = "Removes the 32X cartridge read wait states. Some homebrew made on emulators needs it to run at full frame rate. The 32X processors then run more code in every frame, so emulation needs more of this computer's CPU and can fall below full speed. Not accurate to real hardware; leave off for commercial games. Changes apply at the next start because cartridge timing is part of the machine's save state and replay identity.".into();
            def.enhancement = Some(EnhancementClass::MachineAltering);
            self.schema.push(def);
            let selected =
                usize::from(self.machine.video_hacks.is_some_and(|bits| bits.used(hack)));
            self.selected.push(selected);
            self.active.push(selected);
        }
    }

    /// Add the execution profile for 32X CD.
    pub fn add_x32cd_options(&mut self) {
        if self.index(X32CD_PROFILE_KEY).is_none() {
            self.schema.push(OptionDef {
                description: "Exact enables the debugger. Changing the profile takes effect when the disc is opened again.".into(),
                ..option(
                    X32CD_PROFILE_KEY, "Execution profile", "general",
                    &[("play", "Play"), ("exact", "Exact")], 1,
                )
            });
            self.selected.push(1);
            self.active.push(1);
        }
    }

    #[must_use]
    pub fn x32cd_profile(&self) -> top_core::S32xCdProfile {
        match self.value(X32CD_PROFILE_KEY) {
            Some("play") => top_core::S32xCdProfile::Play,
            _ => top_core::S32xCdProfile::Exact,
        }
    }

    /// The schema for portable hosts, which manage run-ahead themselves.
    #[must_use]
    pub fn portable() -> Self {
        Self::shared(Board::EARLY_NTSC, MdOptions::default(), Schema::Portable)
    }

    /// Settings for an explicitly prepared converter session.
    #[must_use]
    pub fn for_pbc(host: PbcHost, pal: bool) -> Self {
        Self::pbc(host.board(pal), MdOptions::default())
    }

    fn pbc(board: Board, machine: MdOptions) -> Self {
        let mut settings = Self::shared(board, machine, Schema::Converter);
        settings.add_run_ahead();
        settings
    }

    fn shared(board: Board, machine: MdOptions, kind: Schema) -> Self {
        let categories = [
            ("general", "General"),
            ("controls", "Controls"),
            ("video", "Video"),
            ("audio", "Audio"),
            ("hacks", "Accuracy workarounds"),
        ]
        .into_iter()
        .map(|(key, label)| OptionCategory {
            key: key.into(),
            label: label.into(),
            description: label.into(),
        })
        .collect();
        let (region, strap) = region_options(kind);
        let mut schema = vec![
            region,
            strap,
            port_option(0),
            port_option(1),
            OptionDef {
                // A video choice by subject, but it changes the machine:
                // integrity mode locks it.
                enhancement: Some(EnhancementClass::MachineAltering),
                ..option("md_strict_video", "Strict video", "video", TOGGLE, 0)
            },
            OptionDef {
                description: "Selects the colour table used for video output.".into(),
                takes_effect_on_load: false,
                enhancement: Some(EnhancementClass::FinalPresentation),
                ..option(
                    DAC_PROFILE_KEY,
                    "DAC profile",
                    "video",
                    &DAC_PROFILES.map(|(profile, label)| (profile.id, label)),
                    0,
                )
            },
        ];
        let mut selected = vec![
            region_choice(board, kind),
            strap_choice(board, kind),
            1,
            1,
            usize::from(machine.strict_video),
            0,
        ];
        schema.extend(presentation_options());
        selected.extend([usize::from(board.boot_tmss), 0, 0]);
        Self::append_hacks(
            &mut schema,
            &mut selected,
            machine,
            kind == Schema::Converter,
        );
        for definition in audio::options() {
            selected.push(
                definition
                    .values
                    .iter()
                    .position(|v| v.key == definition.default)
                    .expect("audio default is a choice"),
            );
            schema.push(definition);
        }
        schema.extend([crosshair_option(), shot_marker_option()]);
        selected.extend([1, 0]);
        if kind == Schema::Converter {
            schema.push(converter_pad_option());
            selected.push(0);
        } else {
            schema.push(md_m68k_clock_option());
            selected.push(machine.main_clock as usize);
        }
        let devices = DEVICE_IDS
            .into_iter()
            .zip(PORT_TWO)
            .map(|(id, (_, label))| PortDevice {
                id,
                label: (*label).into(),
            })
            .collect();
        Self {
            board,
            enhanced_mix: false,
            machine,
            categories,
            schema,
            active: selected.clone(),
            selected,
            devices,
            cartridge: &BOARD_CHOICES[0],
            detected: None,
        }
    }

    /// Tell the automatic region what the game declares, before a load.
    pub const fn detect_region(&mut self, region: Option<CdRegion>) {
        self.detected = region;
    }

    /// Whether the region comes from the game.
    #[must_use]
    pub fn region_is_automatic(&self) -> bool {
        self.value(MD_REGION_KEY) == Some("auto")
    }

    /// The console region a load with these settings uses. Automatic falls
    /// back to USA when the game declares nothing usable.
    #[must_use]
    pub fn region(&self) -> CdRegion {
        match self.value(MD_REGION_KEY) {
            Some("japan") => CdRegion::Japan,
            Some("europe" | "pal") => CdRegion::Europe,
            Some("auto") => self.automatic_region(),
            _ => CdRegion::Usa,
        }
    }

    /// The region Automatic gives this game, whatever is selected now.
    #[must_use]
    pub fn automatic_region(&self) -> CdRegion {
        self.detected.unwrap_or(CdRegion::Usa)
    }

    /// Choose this game's cartridge board by its [`BOARD_CHOICES`] key.
    /// Returns false, and keeps "Auto", for a key this build does not know.
    pub fn set_cartridge_board(&mut self, key: &str) -> bool {
        let choice = board_choice(key);
        self.cartridge = choice.unwrap_or(&BOARD_CHOICES[0]);
        choice.is_some()
    }

    #[must_use]
    pub const fn cartridge_board(&self) -> &'static BoardChoice {
        self.cartridge
    }

    /// The board a load with these settings runs `bytes` on, chosen or
    /// read from the header, by the loader's own selection.
    ///
    /// # Errors
    /// What the loader would refuse the board with.
    pub fn board_in_use(&self, bytes: &[u8], format: Format) -> Result<CartBoard, MdLoadError> {
        let pal = self.region() == CdRegion::Europe;
        let explicit = self
            .cartridge
            .board(bytes, format, pal)?
            .or(self.machine.cartridge_board);
        select_board(bytes, format, pal, explicit)
    }

    fn append_hacks(
        schema: &mut Vec<OptionDef>,
        selected: &mut Vec<usize>,
        machine: MdOptions,
        pbc: bool,
    ) {
        let defaults = if pbc {
            VideoHacks::PBC_DEFAULT
        } else {
            MdOptions::DEFAULT_HACKS
        };
        let hacks = machine.video_hacks.unwrap_or(defaults);
        for (hack, key, label, _) in HACKS {
            if hack == HackId::SvpClockMultiplier {
                if !pbc {
                    schema.push(svp_clock_option());
                    selected.push(
                        SVP_CLOCK_VALUES
                            .iter()
                            .position(|&(key, _)| {
                                key == svp_clock_key(machine.svp_clock_multiplier)
                            })
                            .unwrap(),
                    );
                }
                continue;
            }
            if hack == HackId::XbandOffline
                || (pbc && hack == HackId::NativeMode4Timing)
                || hack == HackId::PbcMode4SlotPhase
            {
                continue;
            }
            schema.push(option(
                key,
                label,
                "hacks",
                TOGGLE,
                usize::from(defaults.used(hack)),
            ));
            selected.push(usize::from(hacks.used(hack)));
        }
    }

    fn add_run_ahead(&mut self) {
        self.schema.push(OptionDef {
            description: "Shows a predicted picture ahead of the audio. Suspended while the debugger is armed or integrity mode is on.".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::InformedPresentation),
            ..option(RUN_AHEAD_KEY, "Run-ahead", "general", RUN_AHEAD_VALUES, 0)
        });
        self.selected.push(0);
        self.active.push(0);
    }

    fn add_mcd_resolution(&mut self) {
        self.schema.push(OptionDef {
            description: "Draws the pictures the Mega CD rotates or scales with more detail. Uses more CPU. Not accurate to real hardware. Suspended while integrity mode is on. No effect on cartridge or 32X CD games.".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::InformedPresentation),
            ..option(
                MCD_RESOLUTION_KEY,
                "Mega CD scaling detail",
                "video",
                &[("native", "Native"), ("2x", "2×"), ("4x", "4×")],
                0,
            )
        });
        self.selected.push(0);
        self.active.push(0);
    }

    pub(crate) fn internal_resolution(&self) -> Option<top_enhance::Scale> {
        match self.value(MCD_RESOLUTION_KEY) {
            Some("2x") => Some(top_enhance::Scale::Two),
            Some("4x") => Some(top_enhance::Scale::Four),
            _ => None,
        }
    }

    /// Narrow the pre-load catalog once the machine's cartridge is known.
    pub(crate) fn scope_svp(&mut self, present: bool) {
        if !present && let Some(index) = self.index(SVP_CLOCK_KEY) {
            self.schema.remove(index);
            self.selected.remove(index);
            self.active.remove(index);
        }
    }

    /// Remove the 68000 multiplier from a session whose machine ignores it:
    /// only a native cartridge machine has it.
    pub(crate) fn remove_m68k_clock(&mut self) {
        if let Some(index) = self.index(MD_M68K_CLOCK_KEY) {
            self.schema.remove(index);
            self.selected.remove(index);
            self.active.remove(index);
        }
    }

    /// Expose the offline modem option when preparing an XBAND pair.
    pub fn add_xband_hack(&mut self) {
        if self.index("HACK-0022").is_some() {
            return;
        }
        let enabled = self
            .machine
            .video_hacks
            .is_none_or(|hacks| hacks.used(HackId::XbandOffline));
        self.schema.push(option(
            "HACK-0022",
            "XBAND offline modem",
            "hacks",
            TOGGLE,
            1,
        ));
        self.selected.push(usize::from(enabled));
        self.active.push(usize::from(enabled));
    }

    pub(crate) fn scope_xband(&mut self, present: bool) {
        if present {
            self.add_xband_hack();
        } else if let Some(index) = self.index("HACK-0022") {
            self.schema.remove(index);
            self.selected.remove(index);
            self.active.remove(index);
        }
    }

    pub(crate) fn from_system(system: &System<Md>) -> Self {
        if system.is_pbc() {
            let mut settings = Self::pbc(system.md_board(), system.md_options());
            settings.show_converter_pad(system.accessory(PortId::One));
            settings
        } else {
            Self::new(system.md_board(), system.md_options())
        }
    }

    pub(crate) fn from_x32cd(system: &System<top_core::S32xCd>) -> Self {
        // The VDP mask omits cartridge settings such as HACK-0010. Rebuilding
        // the options from it would report a change even on a stock board.
        let mut settings = Self::new(system.x32cd_board(), system.md_options());
        settings.add_x32cd_options();
        let profile = match system.x32cd_profile() {
            top_core::S32xCdProfile::Exact => "exact",
            top_core::S32xCdProfile::Play => "play",
        };
        settings
            .select(X32CD_PROFILE_KEY, profile)
            .expect("the 32X CD schema includes the running profile");
        settings.active.clone_from(&settings.selected);
        settings
    }

    /// Prepare a session from a resolved converter payload. The host chooses
    /// the PBC build explicitly and supplies its pad wiring.
    ///
    /// # Errors
    /// Propagates media or state construction errors from the converter.
    pub fn load_pbc(
        &self,
        host: PbcHost,
        md_pad: bool,
        media: PbcMedia,
        instance: NonZeroU64,
    ) -> Result<NativeSession<Md>, PbcLoadError> {
        let mut options = self.machine;
        options.cartridge_board = None;
        options.strict_video = self.value("md_strict_video") == Some("on");
        options.svp_clock_multiplier = top_core::SvpClockMultiplier::Hardware;
        options.video_hacks = Some(
            self.selected_hacks(VideoHacks::PBC_DEFAULT)
                .with(HackId::NativeMode4Timing, false),
        );
        let system = System::load_pbc(
            host,
            self.region() == CdRegion::Europe,
            md_pad,
            media,
            options,
            instance,
        )?;
        let mut settings = Self::shared(system.md_board(), system.md_options(), Schema::Converter);
        if self.index(RUN_AHEAD_KEY).is_some() {
            settings.add_run_ahead();
        }
        for option in &self.schema {
            if option.key != MD_BOARD_KEY
                && option.key != MD_REGION_KEY
                && let Some(value) = self.value(&option.key)
            {
                let _ = settings.select(&option.key, value);
            }
        }
        settings.show_converter_pad(system.accessory(PortId::One));
        settings.active.clone_from(&settings.selected);
        Ok(NativeSession::configured(system, settings))
    }

    /// Make the converter's pad option name the pad in the first socket.
    pub(crate) fn show_converter_pad(&mut self, attached: Accessory) {
        if let Some(key) = self.index(PbcLaunch::PAD)
            && let Some(index) = PBC_PAD_KINDS.iter().position(|&kind| kind == attached)
        {
            self.selected[key] = index;
            self.active[key] = index;
        }
    }

    /// Select a schema value for the next load.
    ///
    /// # Errors
    /// Refuses unknown keys and values.
    pub fn select(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        let index = self.index(key).ok_or(EventError::Unsupported)?;
        let find = |value: &str| {
            self.schema[index]
                .values
                .iter()
                .position(|entry| entry.key == value)
        };
        self.selected[index] = find(value)
            .or_else(|| find(current_spelling(key, value)?))
            .ok_or(EventError::Unsupported)?;
        if self.is_audio_option(key) {
            self.enhanced_mix = self.audio_enhanced();
        }
        Ok(())
    }

    /// Power on from bytes using the selected settings.
    ///
    /// # Errors
    /// Returns the MD loader's error if content or the selected board is invalid.
    pub fn load(
        &self,
        bytes: &[u8],
        format: Format,
        tmss: Box<[u8]>,
        irom: &[u8],
        instance: NonZeroU64,
    ) -> Result<NativeSession<Md>, MdLoadError> {
        self.load_with_save(bytes, format, tmss, irom, instance, None)
    }

    /// Power on with the host's persisted save-RAM image as the baseline.
    ///
    /// # Errors
    /// Returns the MD loader's error or a save-RAM size mismatch.
    pub fn load_with_save(
        &self,
        bytes: &[u8],
        format: Format,
        tmss: Box<[u8]>,
        irom: &[u8],
        instance: NonZeroU64,
        save: Option<&[u8]>,
    ) -> Result<NativeSession<Md>, MdLoadError> {
        let mut settings = self.clone();
        let mut board = self.load_board();
        let tmss = board.select_tmss(self.value(TMSS_KEY) == Some("on"), tmss);
        let options = self.load_options(bytes, format, board)?;
        let firmware = crate::MdFirmwareIdentity {
            tmss: crate::MediumIdentity::of(&tmss),
            svp: crate::MediumIdentity::of(irom),
        };
        let mut system = System::load_image(board, bytes, format, tmss, irom, options, instance)?;
        if let Some(save) = save
            && system
                .cartridge_board()
                .map_err(MdLoadError::Cartridge)?
                .provenance
                != top_core::cartridge::Provenance::SaveDisabled
        {
            system.import_save(save)?;
        }
        settings.configure_ports(&mut system)?;
        let mut session = NativeSession::configured(system, settings);
        session.staging.firmware = firmware;
        Ok(session)
    }

    /// Power on a USA XBAND cartridge and a separately normalized MD game.
    /// The modem and game accept their standalone battery images.
    ///
    /// # Errors
    /// Returns an invalid cartridge, firmware, port setting or save length.
    pub fn load_xband(
        &self,
        modem: top_core::cartridge::Image,
        game: top_core::cartridge::Image,
        tmss: Box<[u8]>,
        instance: NonZeroU64,
        saves: XbandSaveImages<'_>,
    ) -> Result<NativeSession<Md>, MdLoadError> {
        let mut settings = self.clone();
        settings.add_xband_hack();
        settings.load_pass_through(tmss, saves.game, |board, tmss, options| {
            let mut system = System::load_xband(board, modem, game, tmss, options, instance)?;
            if let Some(save) = saves.modem {
                system.import_save(save)?;
            }
            Ok(system)
        })
    }

    /// Power on a lock-on unit with an optional top cartridge and its battery image.
    ///
    /// # Errors
    /// Refuses invalid media, firmware, port settings or a mismatched battery image.
    pub fn load_lock_on(
        &self,
        unit: top_core::cartridge::LockOnMedia,
        top: Option<top_core::cartridge::Image>,
        tmss: Box<[u8]>,
        instance: NonZeroU64,
        top_save: Option<&[u8]>,
    ) -> Result<NativeSession<Md>, MdLoadError> {
        self.clone()
            .load_pass_through(tmss, top_save, |board, tmss, options| {
                System::load_lock_on(board, unit, top, tmss, options, instance)
            })
    }

    fn load_pass_through(
        mut self,
        tmss: Box<[u8]>,
        fitted_save: Option<&[u8]>,
        build: impl FnOnce(Board, Box<[u8]>, MdOptions) -> Result<System<Md>, MdLoadError>,
    ) -> Result<NativeSession<Md>, MdLoadError> {
        self.cartridge = &BOARD_CHOICES[0];
        let mut board = self.load_board();
        let tmss = board.select_tmss(self.value(TMSS_KEY) == Some("on"), tmss);
        let mut system = build(board, tmss, self.machine_options())?;
        if let Some(save) = fitted_save {
            system.import_xband_game_save(save)?;
        }
        self.configure_ports(&mut system)?;
        Ok(NativeSession::configured(system, self))
    }

    /// Construct an explicit MD+ cartridge with all resident tracks installed.
    /// No Mega CD hardware or MSU-MD routing is involved.
    /// # Errors
    /// Refuses incompatible cartridge boards, media identity, or saved RAM.
    pub fn load_megasd(
        &self,
        content: MegaSdContent<'_>,
    ) -> Result<NativeSession<Md>, MdLoadError> {
        let mut settings = self.clone();
        let mut board = self.load_board();
        let tmss = board.select_tmss(self.value(TMSS_KEY) == Some("on"), content.tmss);
        let mut options = self.load_options(content.bytes, content.format, board)?;
        let mut cartridge = self.board_in_use(content.bytes, content.format)?;
        cartridge.megasd = Some(
            top_core::cartridge::megasd::Config {
                firmware: content.firmware.identity(),
                pack_fingerprint: content.pack_fingerprint,
                ..top_core::cartridge::megasd::Config::default()
            }
            .with_tracks(content.tracks),
        );
        options.cartridge_board = Some(cartridge);
        let mut system = System::load_image(
            board,
            content.bytes,
            content.format,
            tmss,
            &[],
            options,
            content.instance,
        )?;
        system
            .install_megasd_tracks(content.tracks)
            .map_err(MdLoadError::Cartridge)?;
        system
            .install_megasd_audio(content.toc, content.tracks)
            .map_err(MdLoadError::Cartridge)?;
        if let Some(save) = content.save {
            system.import_save(save)?;
        }
        settings.configure_ports(&mut system)?;
        Ok(NativeSession::configured(system, settings))
    }

    pub(crate) fn configure_ports(
        &mut self,
        system: &mut impl ControllerPorts,
    ) -> Result<(), MdLoadError> {
        for (key, port) in PAD_KEYS.into_iter().zip([PortId::One, PortId::Two]) {
            let device = self.selected[self
                .index(key)
                .ok_or(MdLoadError::State(top_core::StateError::InvalidScalar))?];
            if device != 1 {
                system
                    .attach(port, attachment(device))
                    .map_err(|_| MdLoadError::State(top_core::StateError::InvalidScalar))?;
            }
        }
        self.active.clone_from(&self.selected);
        Ok(())
    }

    /// Machine board a load with these settings uses (region override applied).
    #[must_use]
    pub fn load_board(&self) -> Board {
        let region = self.region();
        let mut board = self.board;
        board.pal = region == CdRegion::Europe;
        board.overseas = match self.value(MD_BOARD_KEY) {
            Some("export" | "early") => true,
            Some("domestic" | "early-japan") => false,
            _ => region != CdRegion::Japan,
        };
        board
    }

    fn load_options(
        &self,
        bytes: &[u8],
        format: Format,
        board: Board,
    ) -> Result<MdOptions, MdLoadError> {
        let mut options = self.machine_options();
        if let Some(chosen) = self.cartridge.board(bytes, format, board.pal)? {
            options.cartridge_board = Some(chosen);
        }
        Ok(options)
    }

    fn machine_options(&self) -> MdOptions {
        let mut options = self.machine;
        options.strict_video = self.value("md_strict_video") == Some("on");
        options.svp_clock_multiplier = if options.strict_video {
            top_core::SvpClockMultiplier::Hardware
        } else {
            svp_clock(self.value(SVP_CLOCK_KEY).unwrap_or("1"))
        };
        options.main_clock = if options.strict_video {
            top_core::MainClock::Stock
        } else {
            self.index(MD_M68K_CLOCK_KEY)
                .map_or(top_core::MainClock::Stock, |index| {
                    MAIN_CLOCKS[self.selected[index]]
                })
        };
        options.video_hacks = Some(
            self.selected_hacks(MdOptions::DEFAULT_HACKS)
                .with(HackId::PbcMode4SlotPhase, false),
        );
        options
    }

    fn selected_hacks(&self, defaults: VideoHacks) -> VideoHacks {
        HACKS.iter().fold(defaults, |hacks, &(hack, key, _, _)| {
            self.value(key).map_or(hacks, |setting| {
                hacks.with(
                    hack,
                    if hack == HackId::SvpClockMultiplier {
                        setting != "1"
                    } else {
                        setting == "on"
                    },
                )
            })
        })
    }

    /// Legacy board selection with user-supplied ROMs. Strict video uses
    /// serial timing. Call `load_s32x_profile` to require a specific schedule.
    /// # Errors
    /// Reports invalid cartridge, board, or persistent save data.
    pub fn load_s32x(
        &self,
        bytes: &[u8],
        format: Format,
        tmss: Box<[u8]>,
        firmware: top_core::S32xFirmware,
        instance: NonZeroU64,
        save: Option<&[u8]>,
    ) -> Result<NativeSession<top_core::S32x>, MdLoadError> {
        self.load_s32x_board::<false>(bytes, format, tmss, firmware, instance, save)
    }

    /// Require the selected SH timing profile. Strict video cannot use
    /// the cooperative board and returns `MdLoadError::NeedsProfile`.
    /// # Errors
    /// Reports invalid cartridge, board, or persistent save data.
    pub fn load_s32x_profile<const PEER: bool>(
        &self,
        bytes: &[u8],
        format: Format,
        tmss: Box<[u8]>,
        firmware: top_core::S32xFirmware,
        instance: NonZeroU64,
        save: Option<&[u8]>,
    ) -> Result<NativeSession<top_core::S32xProfile<false, true, PEER>>, MdLoadError> {
        if !PEER && self.value("md_strict_video") == Some("on") {
            return Err(MdLoadError::NeedsProfile);
        }
        self.load_s32x_board::<PEER>(bytes, format, tmss, firmware, instance, save)
    }

    fn load_s32x_board<const PEER: bool>(
        &self,
        bytes: &[u8],
        format: Format,
        tmss: Box<[u8]>,
        firmware: top_core::S32xFirmware,
        instance: NonZeroU64,
        save: Option<&[u8]>,
    ) -> Result<NativeSession<top_core::S32xProfile<false, true, PEER>>, MdLoadError> {
        let mut settings = self.clone();
        let mut board = self.load_board();
        let tmss = board.select_tmss(self.value(TMSS_KEY) == Some("on"), tmss);
        settings.add_s32x_hacks();
        let mut options = self.load_options(bytes, format, board)?;
        let mut hacks = options.video_hacks.unwrap_or(MdOptions::DEFAULT_HACKS);
        for (id, key, _, _) in MARS_HACKS {
            hacks = hacks.with(id, settings.value(key) == Some("on"));
        }
        options.video_hacks = Some(hacks);
        let image = crate::Image::load(bytes, format).map_err(MdLoadError::Image)?;
        let mut system = System::load_cartridge(board, image, tmss, options, firmware, instance)?;
        if let Some(save) = save {
            system.import_save(save)?;
        }
        settings.configure_ports(&mut system)?;
        Ok(NativeSession::configured_s32x(system, settings))
    }

    /// Legacy timing selection for a Mega `EverDrive` PRO cartridge.
    /// Strict video uses serial timing, as on a plain cartridge.
    ///
    /// # Errors
    /// Returns image, board, media or port configuration errors.
    pub fn load_s32x_pro(
        &self,
        bytes: &[u8],
        tmss: Box<[u8]>,
        firmware: top_core::S32xFirmware,
        pro: top_core::ProMount,
        save: Option<&[u8]>,
    ) -> Result<NativeSession<top_core::S32x>, MdLoadError> {
        self.load_s32x_pro_board::<false>(bytes, tmss, firmware, pro, save)
    }

    /// Require the same explicit schedule as on a plain cartridge.
    ///
    /// # Errors
    /// Returns image, board, media or port configuration errors.
    pub fn load_s32x_pro_profile<const PEER: bool>(
        &self,
        bytes: &[u8],
        tmss: Box<[u8]>,
        firmware: top_core::S32xFirmware,
        pro: top_core::ProMount,
        save: Option<&[u8]>,
    ) -> Result<NativeSession<top_core::S32xProfile<false, true, PEER>>, MdLoadError> {
        if !PEER && self.value("md_strict_video") == Some("on") {
            return Err(MdLoadError::NeedsProfile);
        }
        self.load_s32x_pro_board::<PEER>(bytes, tmss, firmware, pro, save)
    }

    fn load_s32x_pro_board<const PEER: bool>(
        &self,
        bytes: &[u8],
        tmss: Box<[u8]>,
        firmware: top_core::S32xFirmware,
        pro: top_core::ProMount,
        save: Option<&[u8]>,
    ) -> Result<NativeSession<top_core::S32xProfile<false, true, PEER>>, MdLoadError> {
        let mut settings = self.clone();
        let mut board = self.load_board();
        let tmss = board.select_tmss(self.value(TMSS_KEY) == Some("on"), tmss);
        settings.add_s32x_hacks();
        let options = self.mars_options();
        let image = crate::Image::load(bytes, Format::Auto).map_err(MdLoadError::Image)?;
        let mut system = System::load_pro_cartridge(
            board,
            &image,
            tmss,
            options,
            firmware,
            NonZeroU64::MIN,
            pro,
            save.unwrap_or_default(),
        )?;
        settings.configure_ports(&mut system)?;
        Ok(NativeSession::configured_s32x(system, settings))
    }

    fn mars_options(&self) -> MdOptions {
        let mut options = self.cd_boot_options();
        let mut hacks = options.video_hacks.unwrap_or(MdOptions::DEFAULT_HACKS);
        for (hack, key, _, _) in MARS_HACKS {
            hacks = hacks.with(hack, self.value(key) == Some("on"));
        }
        options.video_hacks = Some(hacks);
        options
    }

    /// Build a 32X CD Play session with an independently prepared PRO board.
    ///
    /// # Errors
    /// Refuses incompatible firmware, media and board options.
    pub fn load_x32cd_pro(
        &self,
        content: ProCdContent<'_>,
    ) -> Result<NativeSession<top_core::S32xCd>, CdLoadError> {
        let mut settings = self.clone();
        settings.add_x32cd_options();
        let mut board = settings.load_board();
        let tmss = board.select_tmss(self.value(TMSS_KEY) == Some("on"), content.tmss);
        let mut system = System::power_on_32xcd_pro(
            top_core::S32xCdMode1Config::new(
                board,
                settings.mars_options(),
                settings.x32cd_profile(),
                content.firmware,
                content.discs,
                content.inserted,
            ),
            content.image,
            tmss,
            content.board,
            content.battery,
            NonZeroU64::MIN,
        )?;
        settings.configure_ports(&mut system)?;
        settings.active.clone_from(&settings.selected);
        let mut session = NativeSession::configured_x32cd(system, settings);
        if content.battery.is_none() {
            session.stage_initial_pcb_battery();
        }
        Ok(session)
    }

    /// Regional CD BIOS slot implied by the selected machine region.
    #[must_use]
    pub fn cd_region(&self) -> Option<CdRegion> {
        top_core::cd_region_from_board(self.load_board())
    }

    /// Choose one console for this launch, over the player's settings.
    pub fn set_cd_region(&mut self, region: CdRegion) {
        let _ = self.select(MD_REGION_KEY, region_key(region));
        let _ = self.select(MD_BOARD_KEY, "region");
    }

    /// Power on a Model 1 board with no cartridge and explicit `NoDisc` media.
    /// # Errors
    /// Returns BIOS region, board or core construction refusals.
    pub fn load_no_disc(
        &self,
        bios: CdBios,
        strict: bool,
        instance: NonZeroU64,
    ) -> Result<NativeSession<MdCd>, CdLoadError> {
        self.load_disc_set(bios, strict, instance, alloc::vec::Vec::new(), None)
    }

    /// Launch disc boot with a prepared ordered set. The current member is state.
    /// # Errors
    /// Reports invalid media, BIOS or board settings before publishing a session.
    pub fn load_disc_set(
        &self,
        bios: CdBios,
        strict: bool,
        instance: NonZeroU64,
        discs: alloc::vec::Vec<top_core::CdToc>,
        inserted: Option<u32>,
    ) -> Result<NativeSession<MdCd>, CdLoadError> {
        self.load_disc_set_with_slot(bios, strict, instance, discs, inserted, None)
    }

    /// Launch with an optional non-bootable backup board. Install its
    /// battery before the session takes its initial persistence snapshot.
    ///
    /// # Errors
    /// Reports invalid firmware, disc set, board or save geometry.
    pub fn load_disc_set_with_slot(
        &self,
        bios: CdBios,
        strict: bool,
        instance: NonZeroU64,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
        cart: Option<(top_core::cartridge::CdBackupSize, Option<&[u8]>)>,
    ) -> Result<NativeSession<MdCd>, CdLoadError> {
        let mut system = System::power_on_mode2_with_slot(
            self.disc_boot_config(bios, strict),
            Box::default(),
            instance,
            discs,
            inserted,
            cart,
        )?;
        let mut settings = self.clone();
        settings.configure_ports(&mut system)?;
        if system.cd_disc_count() == 0 {
            NativeSession::configured_no_disc(system, settings)
        } else {
            NativeSession::configured_cd(system, settings)
        }
    }

    /// Start a disc-boot 32X CD machine in the selected execution profile.
    ///
    /// # Errors
    /// Reports incompatible firmware, media, or machine options.
    pub fn load_x32cd_disc(
        &self,
        firmware: top_core::S32xCdFirmware,
        discs: Vec<top_core::CdToc>,
        inserted: Option<u32>,
        instance: NonZeroU64,
    ) -> Result<NativeSession<top_core::S32xCd>, CdLoadError> {
        self.load_x32cd_disc_with_pcb(firmware, discs, inserted, instance, None)
    }

    /// Start 32X CD with an optional paged RAM cartridge and battery prefix.
    ///
    /// # Errors
    /// Reports incompatible firmware, media, or machine options.
    pub fn load_x32cd_disc_with_pcb(
        &self,
        firmware: top_core::S32xCdFirmware,
        discs: Vec<top_core::CdToc>,
        inserted: Option<u32>,
        instance: NonZeroU64,
        pcb: Option<(top_core::PcbConfig, &[u8])>,
    ) -> Result<NativeSession<top_core::S32xCd>, CdLoadError> {
        let mut settings = self.clone();
        settings.add_x32cd_options();
        let mut options = settings.cd_boot_options();
        let mut hacks = options.video_hacks.unwrap_or(MdOptions::DEFAULT_HACKS);
        for (hack, key, _, _) in MARS_HACKS {
            hacks = hacks.with(hack, settings.value(key) == Some("on"));
        }
        options.video_hacks = Some(hacks);
        let board = settings.load_board();
        let profile = settings.x32cd_profile();
        let mut system = if let Some((config, bytes)) = pcb {
            System::power_on_32xcd_pcb(
                board,
                options,
                profile,
                firmware,
                discs,
                inserted,
                instance,
                config,
                bytes[..bytes.len().min(config.capacity.len_bytes())].into(),
            )
        } else {
            System::power_on_32xcd_disc_with_profile(
                board, options, profile, firmware, discs, inserted, instance,
            )
        }?;
        settings.configure_ports(&mut system)?;
        settings.active.clone_from(&settings.selected);
        let mut session = NativeSession::configured_x32cd(system, settings);
        if pcb.is_some_and(|(config, bytes)| bytes.len() < config.capacity.len_bytes()) {
            session.stage_initial_pcb_battery();
        }
        Ok(session)
    }

    /// Start a 32X cartridge with an ordered Mega CD tray.
    ///
    /// # Errors
    /// Reports incompatible firmware, media, save data or machine options.
    pub fn load_x32cd_mode1(
        &self,
        content: X32CdMode1Content<'_>,
    ) -> Result<NativeSession<top_core::S32xCd>, CdLoadError> {
        let mut settings = self.clone();
        settings.add_s32x_hacks();
        settings.add_x32cd_options();
        let mut board = settings.load_board();
        let tmss = board.select_tmss(settings.value(TMSS_KEY) == Some("on"), content.tmss);
        let mut options = settings.load_options(content.bytes, Format::Auto, board)?;
        let mut hacks = options.video_hacks.unwrap_or(MdOptions::DEFAULT_HACKS);
        for (hack, key, _, _) in MARS_HACKS {
            hacks = hacks.with(hack, settings.value(key) == Some("on"));
        }
        options.video_hacks = Some(hacks);
        let image = crate::Image::load(content.bytes, Format::Auto).map_err(MdLoadError::Image)?;
        let mut system = System::power_on_32xcd_mode1(
            top_core::S32xCdMode1Config::new(
                board,
                options,
                settings.x32cd_profile(),
                content.firmware,
                content.discs,
                content.inserted,
            ),
            image,
            tmss,
            &[],
            content.save,
            content.instance,
        )?;
        settings.configure_ports(&mut system)?;
        settings.active.clone_from(&settings.selected);
        Ok(NativeSession::configured_x32cd(system, settings))
    }

    /// Resolve the shared Mega CD and Sega PAC disc-boot configuration.
    #[must_use]
    pub fn disc_boot_config(&self, bios: CdBios, strict: bool) -> top_core::Mode2Config {
        top_core::Mode2Config {
            board: self.load_board(),
            options: self.cd_boot_options(),
            bios,
            phase: 0,
            drive_phase: 0,
            strict,
            word: WordRamProfile::default(),
        }
    }

    fn cd_boot_options(&self) -> MdOptions {
        let mut options = self.machine;
        options.cartridge_board = None;
        options.strict_video = self.value("md_strict_video") == Some("on");
        options.video_hacks = Some(
            self.selected_hacks(MdOptions::DEFAULT_HACKS)
                .with(HackId::PbcMode4SlotPhase, false),
        );
        options
    }

    /// Power on a Mode 1 (cartridge + Mega CD) machine under the
    /// non-strict playable profile `msu-md-physical-nonstrict-v15`, with the
    /// imported disc and validated regional BIOS bound at construction.
    ///
    /// # Errors
    /// Returns the Mode 1 loader's error (cartridge, BIOS region/profile or
    /// cartridge-to-CD decode conflict) before any session is published.
    pub fn load_mode1(
        &self,
        content: Mode1Content<'_>,
    ) -> Result<NativeSession<MdCd>, CdLoadError> {
        let Mode1Content {
            bytes,
            format,
            tmss,
            irom,
            bios,
            toc,
            instance,
            save,
        } = content;
        let mut settings = self.clone();
        let mut board = self.load_board();
        let tmss = board.select_tmss(self.value(TMSS_KEY) == Some("on"), tmss);
        let options = self.load_options(bytes, format, board)?;
        let mut system = System::load_mode1(
            Mode1Config {
                board,
                options,
                bios,
                toc,
                phase: 0,
                drive_phase: 0,
                strict: false,
                word: WordRamProfile::default(),
            },
            bytes,
            format,
            tmss,
            irom,
            save,
            instance,
        )?;
        settings.configure_ports(&mut system)?;
        crate::NativeSession::configured_cd(system, settings)
    }

    #[must_use]
    pub fn port_devices(&self) -> &[PortDevice] {
        &self.devices
    }

    // Live events carry the host's resolved choice for one key. Only the
    // host knows whether Custom was selected explicitly or inherited.
    pub(crate) fn update_live(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        self.select(key, value)?;
        if let Some(index) = self
            .index(key)
            .filter(|&i| !self.schema[i].takes_effect_on_load)
        {
            self.active[index] = self.selected[index];
        }
        Ok(())
    }

    fn index(&self, key: &str) -> Option<usize> {
        self.schema.iter().position(|option| option.key == key)
    }

    /// A known option's definition, for the integrity gate's class check.
    pub(crate) fn definition(&self, key: &str) -> Option<&OptionDef> {
        self.index(key).map(|index| &self.schema[index])
    }

    pub(crate) fn dac_profile(&self) -> DacProfile {
        DAC_PROFILES
            .iter()
            .map(|&(profile, _)| profile)
            .find(|profile| Some(profile.id) == self.value(DAC_PROFILE_KEY))
            .expect("DAC selection comes from the profile list")
    }

    pub(crate) fn integrity(
        &self,
        dac: &str,
        video_hacks: VideoHacks,
        svp_cartridge_boot: bool,
        forced: bool,
    ) -> IntegrityReport {
        // Strict video runs the hardware clock whatever is selected.
        let strict = self
            .index("md_strict_video")
            .is_some_and(|index| self.active[index] == 1);
        let options = self
            .schema
            .iter()
            .zip(&self.active)
            .map(|(option, &value)| {
                let value = if (forced
                    && (option.category.as_deref() == Some("audio")
                        || option.key == MCD_RESOLUTION_KEY))
                    || (option.key == MD_M68K_CLOCK_KEY && strict)
                    || (option.key == SVP_CLOCK_KEY
                        && !video_hacks.used(HackId::SvpClockMultiplier))
                    || (option.key == X32_FAST_CARTRIDGE_ROM_KEY
                        && !video_hacks.used(HackId::X32FastCartridgeRom))
                {
                    option.default.clone()
                } else if option.key == DAC_PROFILE_KEY {
                    dac.into()
                } else {
                    option.values[value].key.clone()
                };
                (option.key.clone(), value)
            })
            .collect();
        let hacks = HACKS
            .iter()
            .chain(&MARS_HACKS)
            .filter(|(hack, _, _, _)| match hack {
                HackId::SvpCartridgeBoot => svp_cartridge_boot,
                hack => video_hacks.used(*hack),
            })
            .map(|(_, key, _, _)| (*key).into())
            .collect();
        let mut enhancements = Vec::new();
        if !strict
            && self
                .index(MD_M68K_CLOCK_KEY)
                .is_some_and(|index| self.active[index] != 0)
        {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        if !forced && self.enhanced_mix {
            enhancements.push(EnhancementClass::InformedPresentation);
        }
        IntegrityReport {
            options,
            hacks,
            enhancements,
        }
    }
}

impl OptionSet for MdSettings {
    fn visible_when(&self, key: &str) -> Option<(&str, &str)> {
        audio::visible_when(key)
    }
    fn dependent_edits<'a>(
        &self,
        key: &str,
        to: &str,
        current: &dyn Fn(&str) -> Option<&'a str>,
    ) -> Vec<(&str, alloc::string::String)> {
        audio::dependent_edits(key, to, current)
    }
    fn redraws_held_picture(&self, key: &str) -> bool {
        key == crate::S32X_VIDEO_VIEW_KEY
    }
    /// "Automatic" names the region the host read from the game, once a game
    /// has been examined.
    fn label_context(&self, key: &str, value: Option<&str>) -> Option<&str> {
        (key == MD_REGION_KEY && value == Some("auto"))
            .then(|| self.detected.map(region_key))
            .flatten()
    }
    fn categories(&self) -> &[OptionCategory] {
        &self.categories
    }
    fn schema(&self) -> &[OptionDef] {
        &self.schema
    }
    fn value(&self, key: &str) -> Option<&str> {
        self.index(key)
            .map(|index| self.schema[index].values[self.selected[index]].key.as_str())
    }
}

const fn region_key(region: CdRegion) -> &'static str {
    match region {
        CdRegion::Japan => "japan",
        CdRegion::Usa => "usa",
        CdRegion::Europe => "europe",
    }
}

/// Values that settings files and host events used before the region had its
/// own names.
fn current_spelling(key: &str, value: &str) -> Option<&'static str> {
    Some(match (key, value) {
        (MD_REGION_KEY, "ntsc") => "usa",
        (MD_REGION_KEY, "pal") => "europe",
        (MD_BOARD_KEY, "early") => "export",
        (MD_BOARD_KEY, "early-japan") => "domestic",
        _ => return None,
    })
}

fn region_options(kind: Schema) -> (OptionDef, OptionDef) {
    if kind != Schema::Native {
        return (
            option(MD_REGION_KEY, "Video standard", "general", TV_VALUES, 0),
            option(
                MD_BOARD_KEY,
                "Console board",
                "general",
                &[
                    ("early", "Early Mega Drive (Export)"),
                    ("early-japan", "Early Mega Drive (Japan)"),
                ],
                0,
            ),
        );
    }
    (
        OptionDef {
            description: "The console the game runs on. Automatic reads it from the game and prefers USA, then Japan, then Europe when the game allows several. Europe runs at 50 Hz, the others at 60 Hz.".into(),
            ..option(
                MD_REGION_KEY,
                "Region",
                "general",
                &[
                    ("auto", "Automatic"),
                    ("japan", "Japan"),
                    ("usa", "USA"),
                    ("europe", "Europe"),
                ],
                0,
            )
        },
        OptionDef {
            description: "Whether games see a Japanese or an export console. Change it only for a combination Region does not offer, such as a Japanese console at 50 Hz, which has no Mega CD.".into(),
            ..option(
                MD_BOARD_KEY,
                "Console board",
                "general",
                &[
                    ("region", "Match the region"),
                    ("export", "Export"),
                    ("domestic", "Japanese"),
                ],
                0,
            )
        },
    )
}

/// The region row's place for a session built from `board`. The default
/// console stays on Automatic.
fn region_choice(board: Board, kind: Schema) -> usize {
    match (kind, board.pal, board.overseas) {
        (Schema::Native, true, _) => 3,
        (Schema::Native, false, false) => 1,
        (Schema::Native, false, true) => 0,
        (_, pal, _) => usize::from(pal),
    }
}

/// The strap row's place: it follows the region, except on a domestic board
/// at 50 Hz.
fn strap_choice(board: Board, kind: Schema) -> usize {
    match kind {
        Schema::Native if board.pal && !board.overseas => 2,
        Schema::Native => 0,
        _ => usize::from(!board.overseas),
    }
}

const TV_VALUES: &[(&str, &str)] = &[("ntsc", "NTSC"), ("pal", "PAL")];

/// The television an export Master System is built for.
#[must_use]
pub fn sms_tv_option() -> OptionDef {
    option(SMS_TV_KEY, "Video standard", "general", TV_VALUES, 0)
}

fn presentation_options() -> [OptionDef; 3] {
    [
        OptionDef {
            description: "Use the selected TMSS firmware or the built-in open boot ROM.".into(),
            ..option(TMSS_KEY, "TMSS firmware", "general", TOGGLE, 0)
        },
        OptionDef {
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
            ..option(
                INTERLACE_KEY,
                "Interlace presentation",
                "video",
                &[
                    ("bob", "Bob"),
                    ("weave", "Weave"),
                    ("single", "Single field"),
                ],
                0,
            )
        },
        OptionDef {
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
            ..option(
                APERTURE_KEY,
                "Video area",
                "video",
                &[("active", "Active area"), ("aperture", "Full aperture")],
                0,
            )
        },
    ]
}

fn option(
    key: &str,
    label: &str,
    category: &str,
    values: &[(&str, &str)],
    default: usize,
) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: label.into(),
        category: Some(category.into()),
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: values[default].0.into(),
        takes_effect_on_load: true,
        // A hack is configuration at its default and alters the machine away
        // from it (ADR-0005 §8.2). The schema holds the class of a change;
        // `top_host_api::entry_list` gives the class of the value in use.
        enhancement: Some(if category == "hacks" {
            EnhancementClass::MachineAltering
        } else {
            EnhancementClass::Configuration
        }),
    }
}

const fn attachment(device: usize) -> InputEvent {
    if DEVICE_IDS[device] == MD_EA_TAP {
        return InputEvent::EaAttach {
            sockets: Some([top_core::Socket::Pad6; 4]),
            held: [0; 4],
        };
    }
    let mut plug = Attachment::single(ACCESSORIES[device], 0);
    if matches!(plug.kind, Accessory::TeamPlayer) {
        plug.sockets = [top_core::Socket::Pad6; 4];
    }
    InputEvent::Attach(plug)
}

pub(crate) trait ControllerPorts {
    fn tap_bus(&self) -> (bool, usize);
    fn key_capacity(&self, port: PortId) -> usize;
    fn attached(&self, port: PortId) -> Accessory;
    fn attach(&mut self, port: PortId, event: InputEvent) -> Result<(), top_core::SubmitError>;
}
impl ControllerPorts for System<Md> {
    fn tap_bus(&self) -> (bool, usize) {
        self.multitap_bus()
    }
    fn key_capacity(&self, port: PortId) -> usize {
        self.keyboard_capacity(port)
    }
    fn attached(&self, port: PortId) -> Accessory {
        self.accessory(port)
    }
    fn attach(&mut self, port: PortId, event: InputEvent) -> Result<(), top_core::SubmitError> {
        self.submit_input(self.cut(), port, event)
    }
}
impl<const PEER: bool> ControllerPorts for System<top_core::S32xProfile<false, true, PEER>> {
    fn tap_bus(&self) -> (bool, usize) {
        self.multitap_bus()
    }
    fn key_capacity(&self, port: PortId) -> usize {
        self.keyboard_capacity(port)
    }
    fn attached(&self, port: PortId) -> Accessory {
        self.accessory(port)
    }
    fn attach(&mut self, port: PortId, event: InputEvent) -> Result<(), top_core::SubmitError> {
        self.submit_input(self.cut(), port, event)
    }
}
impl ControllerPorts for System<MdCd> {
    fn tap_bus(&self) -> (bool, usize) {
        self.multitap_bus()
    }
    fn key_capacity(&self, port: PortId) -> usize {
        self.keyboard_capacity(port)
    }
    fn attached(&self, port: PortId) -> Accessory {
        self.accessory(port)
    }
    fn attach(&mut self, port: PortId, event: InputEvent) -> Result<(), top_core::SubmitError> {
        self.submit_input(self.next_md_tick(), port, event)
    }
}
impl ControllerPorts for System<top_core::S32xCd> {
    fn tap_bus(&self) -> (bool, usize) {
        self.multitap_bus()
    }
    fn key_capacity(&self, port: PortId) -> usize {
        self.keyboard_capacity(port)
    }
    fn attached(&self, port: PortId) -> Accessory {
        self.accessory(port)
    }
    fn attach(&mut self, port: PortId, event: InputEvent) -> Result<(), top_core::SubmitError> {
        self.submit_x32cd_input(port, event)
    }
}

impl<C: top_core::Composition> PortSet for NativeSession<C>
where
    System<C>: ControllerPorts + crate::SessionSystem<Settings = MdSettings>,
{
    fn keyboard_capacity(&self, port: u32) -> usize {
        md_port(port).map_or(0, |port| {
            let bytes = self.system.key_capacity(port);
            if matches!(
                self.system.attached(port),
                Accessory::Ps2Low | Accessory::Ps2High
            ) {
                bytes / 8
            } else {
                bytes
            }
        })
    }
    fn devices(&self, port: u32) -> &[PortDevice] {
        if md_port(port).is_ok() {
            &self.settings.devices[..if port == 1 {
                PORT_TWO.len()
            } else {
                PADS.len()
            }]
        } else {
            &[]
        }
    }
    fn device(&self, port: u32) -> Option<u32> {
        let id = md_port(port).ok()?;
        if self.settings.index(PbcLaunch::PAD).is_some() {
            let attached = self.system.attached(id);
            return PBC_PAD_KINDS
                .iter()
                .position(|&kind| kind == attached)
                .map(|index| PBC_PAD_DEVICES[index]);
        }
        if self.system.tap_bus().0 {
            return Some(if port == 1 { MD_EA_TAP } else { 0 });
        }
        let attached = self.system.attached(id);
        if attached == Accessory::Justifier
            && self.settings.value(PAD_KEYS[port as usize]) == Some("justifiers")
        {
            return Some(772);
        }
        ACCESSORIES
            .iter()
            .position(|&a| a == attached)
            .map(|index| DEVICE_IDS[index])
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        crate::verify::check_live_port(self.integrity_gate.active_claim())?;
        self.plug(port, device)
    }
}

#[allow(private_bounds)] // Nothing here is public.
impl<C: top_core::Composition> NativeSession<C>
where
    System<C>: ControllerPorts + crate::SessionSystem<Settings = MdSettings>,
{
    /// Plug a device in, for the player or for a movie.
    pub(crate) fn plug(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let id = md_port(port).map_err(|_| ControlError::Invalid)?;
        if let Some(key) = self.settings.index(PbcLaunch::PAD) {
            // The converter reads two pad kinds. A plain libretro JOYPAD
            // keeps the pad that is plugged in.
            if device == 1 {
                return Ok(());
            }
            let index = PBC_PAD_DEVICES
                .iter()
                .position(|&id| id == device)
                .ok_or(ControlError::Unsupported)?;
            if self.system.attached(id) != PBC_PAD_KINDS[index] {
                self.system
                    .attach(
                        id,
                        InputEvent::Attach(Attachment::single(PBC_PAD_KINDS[index], 0)),
                    )
                    .map_err(|err| match err {
                        top_core::SubmitError::Full => ControlError::Refused,
                        top_core::SubmitError::Invalid | top_core::SubmitError::Past => {
                            ControlError::Invalid
                        }
                    })?;
                self.record_port_change(port, device);
            }
            if port == 0 {
                self.settings.active[key] = index;
                self.settings.selected[key] = index;
            }
            return Ok(());
        }
        // A plain libretro JOYPAD chooses the default subtype.
        let device = match device {
            1 => DEVICE_IDS[1],
            4 if port == 1 => DEVICE_IDS[PADS.len()],
            other => other,
        };
        let index = DEVICE_IDS
            .iter()
            .position(|&id| id == device)
            .ok_or(ControlError::Unsupported)?;
        if port != 1 && index >= PADS.len() {
            return Err(ControlError::Unsupported);
        }
        let port = port as usize;
        let key = self
            .settings
            .index(PAD_KEYS[port])
            .ok_or(ControlError::Invalid)?;
        let (ea, room) = self.system.tap_bus();
        let selects_ea = device == MD_EA_TAP;
        let unplug_ea = ea && port == 1 && !selects_ea;
        let changed = if selects_ea {
            !ea
        } else {
            self.system.attached(id) != ACCESSORIES[index]
        };
        if unplug_ea {
            if room < 1 + usize::from(changed) {
                return Err(ControlError::Refused);
            }
            self.system
                .attach(
                    id,
                    InputEvent::EaAttach {
                        sockets: None,
                        held: [0; 4],
                    },
                )
                .map_err(|_| ControlError::Refused)?;
        }
        if changed {
            self.system
                .attach(id, attachment(index))
                .map_err(|err| match err {
                    top_core::SubmitError::Full => ControlError::Refused,
                    top_core::SubmitError::Invalid | top_core::SubmitError::Past => {
                        ControlError::Invalid
                    }
                })?;
        }
        if self.settings.active[key] != index || changed || unplug_ea {
            self.record_port_change([0, 1][port], DEVICE_IDS[index]);
        }
        self.settings.active[key] = index;
        self.settings.selected[key] = index;
        Ok(())
    }
}

/// Resolve an MD controller option to its physical port and frontend device ID.
#[must_use]
pub fn md_port_choice(key: &str, value: &str) -> Option<(u32, u32)> {
    let port = PAD_KEYS.iter().position(|&k| k == key)?;
    let choices = if port == 0 { PADS } else { PORT_TWO };
    let choice = choices.iter().position(|&(v, _)| v == value)?;
    Some(([0, 1][port], DEVICE_IDS[choice]))
}

/// Plug the chosen pad into both converter sockets at the session cut. Each
/// socket is one recorded port change, so a recording replays the swap.
pub(crate) fn swap_converter_pad(
    session: &mut NativeSession<top_core::Md>,
    value: &str,
) -> Result<(), EventError> {
    let index = PBC_PADS
        .iter()
        .position(|&(key, _)| key == value)
        .ok_or(EventError::Unsupported)?;
    for port in [0, 1] {
        session
            .plug(port, PBC_PAD_DEVICES[index])
            .map_err(port_option_error)?;
    }
    Ok(())
}

pub(crate) fn apply_port_option(
    session: &mut impl PortSet,
    choice: Option<(u32, u32)>,
) -> Result<(), EventError> {
    let (port, device) = choice.ok_or(EventError::Unsupported)?;
    session.set_device(port, device).map_err(port_option_error)
}

/// How a controller option reports what the port refused.
pub(crate) fn port_option_error(error: ControlError) -> EventError {
    match error {
        ControlError::Refused => EventError::Full,
        _ => EventError::Unsupported,
    }
}

fn port_option(port: usize) -> OptionDef {
    OptionDef {
        description: "Choose what is plugged into this port.".into(),
        takes_effect_on_load: false,
        ..option(
            PAD_KEYS[port],
            if port == 0 {
                "Controller 1"
            } else {
                "Controller 2"
            },
            "controls",
            if port == 0 { PADS } else { PORT_TWO },
            1,
        )
    }
}

fn shot_marker_option() -> OptionDef {
    OptionDef {
        description:
            "Briefly mark shots, off-screen reloads and Justifier Start over the game image.".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
        ..option(
            GUN_SHOT_MARKER_KEY,
            "Show shot marker",
            "controls",
            TOGGLE,
            0,
        )
    }
}

fn crosshair_option() -> OptionDef {
    OptionDef {
        description:
            "Show a crosshair over the game image. Mouse aiming stays enabled when hidden.".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
        ..option(
            GUN_CROSSHAIR_KEY,
            "Light-gun crosshair",
            "controls",
            TOGGLE,
            1,
        )
    }
}

pub const SMS_APERTURE_KEY: &str = "sms_aperture";
pub const SMS_PORT_KEYS: [&str; 2] = ["sms_port_1", "sms_port_2"];
pub const SMS_SWAP_EYES_KEY: &str = "top_sms_swap_eyes";
pub const SMS_3D_KEY: &str = "top_sms_3d";
pub const SMS_3D_DEFAULT: &str = "anaglyph-red-blue";
pub const SMS_ANAGLYPH_COLOUR_KEY: &str = "top_sms_anaglyph_colour";

const SMS_3D_VIEWS: &[(&str, &str)] = &[
    (SMS_3D_DEFAULT, "Red/blue glasses"),
    ("anaglyph-red-cyan", "Red/cyan glasses"),
    ("anaglyph-green-magenta", "Green/magenta glasses"),
    ("left", "Left eye only"),
    ("right", "Right eye only"),
    ("both", "Both eyes, alternating (flickers)"),
];

#[derive(Clone, Copy)]
enum Sms3dView {
    Eye(top_core::sms::ShutterEye),
    Both,
    Anaglyph(Anaglyph),
}

pub const SMS_GLASSES_KEY: &str = "top_sms_glasses";
pub const SMS_PHASER: u32 = 4;
pub const SMS_PADDLE: u32 = 5;
pub const SMS_SPORTS_PAD: u32 = 2; // libretro mouse
const SMS_DEVICES: [(u32, &str, &str); 4] = [
    (1, "pad", "Master System pad"),
    (SMS_PHASER, "phaser", "Light Phaser"),
    (SMS_PADDLE, "paddle", "Paddle controller"),
    (SMS_SPORTS_PAD, "sports-pad", "Sports Pad"),
];

pub(crate) fn sms_port_choice(key: &str, value: &str) -> Option<(u32, u32)> {
    let port = SMS_PORT_KEYS.iter().position(|&k| k == key)?;
    let &(device, _, _) = SMS_DEVICES.iter().find(|&&(_, v, _)| v == value)?;
    Some(([0, 1][port], device))
}

fn sms_devices(board: crate::SmsBoard) -> Vec<(u32, &'static str, &'static str)> {
    SMS_DEVICES
        .iter()
        .filter(|&&(id, _, _)| match id {
            SMS_PHASER => board != crate::SmsBoard::Mark3Ntsc,
            SMS_SPORTS_PAD => board.export_sms(),
            _ => true,
        })
        .copied()
        .collect()
}

#[must_use]
pub fn sms_glasses_option() -> OptionDef {
    OptionDef {
        description: "Show SegaScope 3-D games in 3-D. Off shows one full-colour eye picture without stereo flicker.".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
        ..option(SMS_GLASSES_KEY, "3-D", "video", TOGGLE, 0)
    }
}

#[must_use]
pub fn sms_3d_option() -> OptionDef {
    OptionDef {
        description: "Pick the glasses you have. The red (or green) lens goes over your left eye. If the game has a 3-D option in its menu, turn it on.".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
        ..option(SMS_3D_KEY, "Glasses", "video", SMS_3D_VIEWS, 0)
    }
}

#[must_use]
pub fn sms_swap_eyes_option() -> OptionDef {
    OptionDef {
        description: "Show the left-eye picture to the right eye and vice versa. Try this if the 3-D effect looks wrong or doesn't appear.".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
        ..option(SMS_SWAP_EYES_KEY, "Swap eyes", "video", TOGGLE, 0)
    }
}

#[must_use]
pub fn sms_anaglyph_colour_option() -> OptionDef {
    OptionDef {
        description:
            "Reduced colour usually looks cleaner through coloured lenses, with less ghosting."
                .into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
        ..option(
            SMS_ANAGLYPH_COLOUR_KEY,
            "3-D colour",
            "video",
            &[("colour", "Full colour"), ("half-colour", "Reduced colour")],
            0,
        )
    }
}

fn enhanced_psg_option() -> OptionDef {
    let mut enhanced = option(
        top_host_api::ENHANCED_PSG_KEY,
        top_host_api::ENHANCED_PSG_LABEL,
        "audio",
        &[("off", "Off"), ("on", "On")],
        0,
    );
    enhanced.description = top_host_api::ENHANCED_PSG_HELP.into();
    enhanced.enhancement = Some(EnhancementClass::MachineAltering);
    enhanced
}

/// Resolved settings for the export NTSC SMS2 and native Game Gear profiles.
/// Choosing a different board profile requires a new session.
#[derive(Clone)]
pub struct SmsSettings {
    enhanced_psg: bool,
    board: top_core::sms::SmsBoard,
    cartridge_board: sms::BoardChoice,
    discrete_hacks: VideoHacks,
    schema: Vec<OptionDef>,
    devices: Vec<PortDevice>,
    selected: [u32; 2],
    glasses: bool,
    view: Sms3dView,
    pub(crate) eye_order: EyeOrder,
    pub(crate) anaglyph_colour: Colour,
    pub(crate) overscan: bool,
}

impl SmsSettings {
    #[must_use]
    #[allow(clippy::too_many_lines)] // The fixed board policy and option definitions stay together.
    pub fn new(board: top_core::sms::SmsBoard) -> Self {
        let gg = board.is_gg();
        let mut schema = vec![
            option(
                "sms_profile",
                "Board profile",
                "system",
                &[(board.key(), board.label())],
                0,
            ),
            option(
                "sms_boot",
                "Boot",
                "system",
                &[("direct", "Direct cartridge")],
                0,
            ),
            option(
                "sms_ports",
                "Controller wiring",
                "system",
                &[if gg {
                    ("local", "Local pad and Start")
                } else if board.is_sc() {
                    ("keyboard-pads", "Keyboard, two pads and RESET")
                } else {
                    ("two-pad", "Two pads and console Pause")
                }],
                0,
            ),
            option(
                "sms_audio_route",
                "Audio routing",
                "system",
                &[if gg {
                    ("headphones", "Stereo headphones")
                } else {
                    ("mono", "Mono PSG")
                }],
                0,
            ),
            option(
                SMS_APERTURE_KEY,
                "Video area",
                "video",
                if gg {
                    &[("lcd", "LCD window")]
                } else {
                    &[("active", "Active picture"), ("overscan", "Show overscan")]
                },
                0,
            ),
        ];
        schema[4].takes_effect_on_load = false;
        schema[4].enhancement = Some(EnhancementClass::FinalPresentation);
        for def in &mut schema[..4] {
            def.category = None;
            def.description =
                alloc::format!("{}. Fixed when the session is constructed.", def.label);
        }
        schema[4].description = if gg {
            "Show the Game Gear's LCD window."
        } else if board.is_pal() {
            "Show the PAL TV border above and below the active picture."
        } else {
            "Show the TV border above and below the active picture."
        }
        .into();
        let discrete_hacks = if board.is_discrete_ti() {
            if board.is_sc() {
                schema
                    .extend(SC_HACKS.map(|(_, key, label)| option(key, label, "hacks", TOGGLE, 1)));
            }
            VideoHacks::STRICT.with(HackId::ScBusRead, board.is_sc())
        } else {
            schema.push(enhanced_psg_option());
            VideoHacks::STRICT
        };
        let devices = if board.is_discrete_ti() {
            vec![PortDevice {
                id: 1,
                label: "SG/SC pad".into(),
            }]
        } else if gg {
            vec![PortDevice {
                id: 1,
                label: "Game Gear pad".into(),
            }]
        } else {
            let choices = sms_devices(board);
            let values: Vec<_> = choices
                .iter()
                .map(|&(_, key, label)| (key, label))
                .collect();
            for key in SMS_PORT_KEYS {
                schema.push(OptionDef {
                    takes_effect_on_load: false,
                    ..option(key, "Controller", "controls", &values, 0)
                });
            }
            schema.push(sms_glasses_option());
            schema.push(sms_3d_option());
            schema.push(sms_anaglyph_colour_option());
            schema.push(sms_swap_eyes_option());
            choices
                .iter()
                .map(|&(id, _, label)| PortDevice {
                    id,
                    label: label.into(),
                })
                .collect()
        };
        Self {
            enhanced_psg: false,
            board,
            cartridge_board: sms::BoardChoice::default(),
            discrete_hacks,
            schema,
            overscan: false,
            devices,
            selected: [1; 2],
            glasses: false,
            view: Sms3dView::Anaglyph(Anaglyph::RedBlue),
            anaglyph_colour: Colour::Original,
            eye_order: EyeOrder::Normal,
        }
    }

    /// Select a registered discrete-board hypothesis for the next boot.
    #[must_use]
    pub const fn with_discrete_hack(mut self, hack: HackId, enabled: bool) -> Self {
        if matches!(hack, HackId::ScBusRead) && self.board.is_sc() {
            self.discrete_hacks = self.discrete_hacks.with(hack, enabled);
        }
        self
    }

    pub(crate) fn sync_discrete_hacks(&mut self, hacks: VideoHacks) {
        self.discrete_hacks = hacks;
    }

    #[must_use]
    pub const fn with_enhanced_psg(mut self, enabled: bool) -> Self {
        self.enhanced_psg = enabled;
        self
    }

    #[must_use]
    pub const fn enhanced_psg(&self) -> bool {
        self.enhanced_psg
    }

    #[must_use]
    pub fn with_device(mut self, port: u32, key: &str) -> Self {
        if let Some(&(id, _, _)) = SMS_DEVICES.iter().find(|&&(_, name, _)| name == key) {
            let _ = self.set_device(port, id);
        }
        self
    }

    #[must_use]
    pub fn with_3d(mut self, key: &str) -> Self {
        self.set_3d(key);
        self
    }

    #[must_use]
    pub const fn with_glasses(mut self, enabled: bool) -> Self {
        self.glasses = enabled && !self.board.is_gg() && !self.board.is_discrete_ti();
        self
    }

    pub(crate) fn set_glasses(&mut self, key: &str) -> bool {
        if self.board.is_gg() || self.board.is_discrete_ti() {
            return false;
        }
        self.glasses = match key {
            "on" => true,
            "off" => false,
            _ => return false,
        };
        true
    }

    pub(crate) fn shows_eye(&self, picture: Option<top_core::sms::ShutterEye>) -> bool {
        let picture = picture.map(|eye| match (self.eye_order, eye) {
            (EyeOrder::Swapped, top_core::sms::ShutterEye::Left) => {
                top_core::sms::ShutterEye::Right
            }
            (EyeOrder::Swapped, top_core::sms::ShutterEye::Right) => {
                top_core::sms::ShutterEye::Left
            }
            (EyeOrder::Normal, eye) => eye,
        });
        !self.glasses
            || !matches!((self.view, picture), (Sms3dView::Eye(selected), Some(shown)) if selected != shown)
    }

    pub(crate) fn anaglyph(&self) -> Option<Anaglyph> {
        match self.view {
            Sms3dView::Anaglyph(mode) if self.glasses => Some(mode),
            _ => None,
        }
    }

    pub(crate) const fn monocular(&self) -> bool {
        !self.glasses
    }

    pub(crate) fn set_3d(&mut self, key: &str) -> bool {
        use top_core::sms::ShutterEye;
        if self.board.is_gg() || self.board.is_discrete_ti() {
            return false;
        }
        self.view = match key {
            "left" => Sms3dView::Eye(ShutterEye::Left),
            "right" => Sms3dView::Eye(ShutterEye::Right),
            "both" => Sms3dView::Both,
            SMS_3D_DEFAULT => Sms3dView::Anaglyph(Anaglyph::RedBlue),
            "anaglyph-red-cyan" => Sms3dView::Anaglyph(Anaglyph::RedCyan),
            "anaglyph-green-magenta" => Sms3dView::Anaglyph(Anaglyph::GreenMagenta),
            _ => return false,
        };
        true
    }

    #[must_use]
    pub fn with_swap_eyes(mut self, enabled: bool) -> Self {
        self.set_swap_eyes(if enabled { "on" } else { "off" });
        self
    }

    pub(crate) fn set_swap_eyes(&mut self, key: &str) -> bool {
        if self.board.is_gg() || self.board.is_discrete_ti() {
            return false;
        }
        self.eye_order = match key {
            "on" => EyeOrder::Swapped,
            "off" => EyeOrder::Normal,
            _ => return false,
        };
        true
    }

    #[must_use]
    pub fn with_anaglyph_colour(mut self, key: &str) -> Self {
        self.set_anaglyph_colour(key);
        self
    }

    pub(crate) fn set_anaglyph_colour(&mut self, key: &str) -> bool {
        if self.board.is_gg() || self.board.is_discrete_ti() {
            return false;
        }
        self.anaglyph_colour = match key {
            "colour" => Colour::Original,
            "half-colour" => Colour::Half,
            _ => return false,
        };
        true
    }

    #[must_use]
    pub const fn board(&self) -> crate::SmsBoard {
        self.board
    }

    pub(crate) fn set_firmware_boot(&mut self) {
        self.schema[1].values[0].key = "bios".into();
        self.schema[1].values[0].label = "User BIOS".into();
        self.schema[1].default = "bios".into();
    }

    #[must_use]
    pub const fn with_overscan(mut self, enabled: bool) -> Self {
        self.overscan = enabled && !self.board.is_gg() && !self.board.is_discrete_ti();
        self
    }

    #[must_use]
    pub const fn with_cartridge_board(mut self, choice: sms::BoardChoice) -> Self {
        self.cartridge_board = choice.for_system(self.board.cartridge_system());
        self
    }

    #[must_use]
    pub fn cartridge_board(&self, bytes: u64) -> sms::Selection {
        if self.board.is_discrete_ti() {
            if let Some(sms::BoardRequest::Supported(board)) = self.cartridge_board.request() {
                sms::Selection {
                    board,
                    provenance: sms::Provenance::Override,
                }
            } else {
                sms::Selection {
                    board: sms::Board::for_sg_payload(bytes),
                    provenance: sms::Provenance::Default,
                }
            }
        } else {
            self.cartridge_board.select(bytes)
        }
    }

    /// Describe the effective SG/SC wiring and the highest reachable ROM offset.
    #[must_use]
    pub fn discrete_cartridge_notice(&self, identity: sms::PayloadIdentity) -> Option<String> {
        if !self.board.is_discrete_ti() {
            return None;
        }
        let selection = sms::select_sg_board(
            identity,
            self.cartridge_board.request(),
            None,
            sms::sg_board_exceptions(self.board.cartridge_system()),
        )
        .ok()?;
        let source = match selection.provenance {
            sms::Provenance::Default => String::from("Inferred from the cartridge size."),
            sms::Provenance::Override => String::from("You chose this board."),
            sms::Provenance::Manifest => String::from("Selected by cartridge manifest."),
            sms::Provenance::Exception {
                compatibility: false,
                reference,
                ..
            } => alloc::format!("SHA-256 → {reference}."),
            sms::Provenance::Exception { reference, .. } => {
                alloc::format!("Board chosen by a compatibility exception ({reference}).")
            }
        };
        let bytes = identity.bytes;
        let extent = selection.board.sg_rom_aperture(bytes)?;
        Some(alloc::format!(
            "{}. {source} ROM addressable through {extent} of {bytes} bytes.",
            selection.board.label()
        ))
    }

    /// Boot an extracted payload using resolved wiring and an optional keyed battery save.
    ///
    /// # Errors
    /// Refuses incompatible battery SRAM or an invalid machine layout.
    pub fn load(
        self,
        payload: Box<[u8]>,
        wiring: Option<top_core::cartridge::sms::Board>,
        save: Option<crate::SmsBatterySave<'_>>,
        instance: NonZeroU64,
    ) -> Result<crate::SmsSession, top_core::StateError> {
        self.load_with_firmware(payload, wiring, save, None, instance)
    }

    /// # Errors
    /// Refuses incompatible firmware, battery SRAM or an invalid machine layout.
    pub fn load_with_firmware(
        self,
        payload: Box<[u8]>,
        wiring: Option<top_core::cartridge::sms::Board>,
        save: Option<crate::SmsBatterySave<'_>>,
        bios: Option<crate::SmsBios>,
        instance: NonZeroU64,
    ) -> Result<crate::SmsSession, top_core::StateError> {
        let wiring = if self.board.is_discrete_ti() {
            match self.cartridge_board.request() {
                Some(sms::BoardRequest::Supported(board)) => Some(board),
                _ => wiring,
            }
        } else {
            let selected = self.cartridge_board(payload.len() as u64);
            Some(if selected.inferred() {
                wiring.unwrap_or(selected.board)
            } else {
                selected.board
            })
        };
        let system = if self.board.is_discrete_ti() {
            if bios.is_some() || self.enhanced_psg {
                return Err(top_core::StateError::Identity);
            }
            System::sg_boot_configured(
                self.board,
                payload,
                wiring,
                save,
                self.discrete_hacks,
                instance,
            )?
        } else {
            System::sms_boot_configured(
                self.board,
                payload,
                wiring,
                save,
                bios,
                self.enhanced_psg,
                instance,
            )?
        };
        Ok(crate::SmsSession::configured_sms(system, self))
    }
}

impl OptionSet for SmsSettings {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.schema
    }
    fn value(&self, key: &str) -> Option<&str> {
        use top_core::sms::ShutterEye;
        if key == top_host_api::ENHANCED_PSG_KEY {
            return Some(if self.enhanced_psg { "on" } else { "off" });
        }
        if self.board.is_sc() {
            for (hack, option, _) in SC_HACKS {
                if key == option {
                    return Some(if self.discrete_hacks.used(hack) {
                        "on"
                    } else {
                        "off"
                    });
                }
            }
        }
        if key == SMS_APERTURE_KEY && self.overscan {
            return Some("overscan");
        }
        if !self.board.is_gg() && !self.board.is_discrete_ti() {
            if key == SMS_SWAP_EYES_KEY {
                return Some(if matches!(self.eye_order, EyeOrder::Swapped) {
                    "on"
                } else {
                    "off"
                });
            }
            if key == SMS_GLASSES_KEY {
                return Some(if self.glasses { "on" } else { "off" });
            }
            if key == SMS_3D_KEY {
                return Some(match self.view {
                    Sms3dView::Eye(ShutterEye::Left) => "left",
                    Sms3dView::Eye(ShutterEye::Right) => "right",
                    Sms3dView::Both => "both",
                    Sms3dView::Anaglyph(Anaglyph::RedBlue) => SMS_3D_DEFAULT,
                    Sms3dView::Anaglyph(Anaglyph::RedCyan) => "anaglyph-red-cyan",
                    Sms3dView::Anaglyph(Anaglyph::GreenMagenta) => "anaglyph-green-magenta",
                });
            }
            if key == SMS_ANAGLYPH_COLOUR_KEY {
                return Some(match self.anaglyph_colour {
                    Colour::Original => "colour",
                    Colour::Half => "half-colour",
                });
            }
        }
        if !self.board.is_gg() {
            if let Some(port) = SMS_PORT_KEYS.iter().position(|&candidate| candidate == key) {
                return SMS_DEVICES
                    .iter()
                    .find_map(|&(id, key, _)| (id == self.selected[port]).then_some(key));
            }
        }
        self.schema
            .iter()
            .find(|def| def.key == key)
            .map(|def| def.default.as_str())
    }
}

impl PortSet for SmsSettings {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < if self.board.is_gg() { 1 } else { 2 } {
            &self.devices
        } else {
            &[]
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (!self.devices(port).is_empty()).then(|| self.selected[port as usize])
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.devices(port).iter().any(|entry| entry.id == device) {
            self.selected[port as usize] = device;
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The option tables repeat the registry's IDs and titles.
    #[test]
    fn hack_tables_match_the_registry() {
        const REGISTRY: &str = include_str!("../../../docs/hacks/REGISTRY.toml");
        let entries: Vec<(&str, &str)> = REGISTRY
            .split("[[hacks]]")
            .skip(1)
            // The header comment names `[[hacks]]` twice. Those pieces hold
            // only comment lines, so they have no field and are skipped.
            .filter_map(|entry| {
                let field = |key: &str| {
                    entry.lines().find_map(|line| {
                        let (k, v) = line.split_once(" = ")?;
                        (k == key).then(|| v.trim().trim_matches('"'))
                    })
                };
                Some((field("id")?, field("title")?))
            })
            .collect();
        assert!(!entries.is_empty(), "the registry was read");
        let tables = HACKS
            .iter()
            .chain(&MARS_HACKS)
            .map(|&(hack, key, _, title)| (hack, key, title))
            .chain(SC_HACKS)
            .chain(NGCD_HACKS);
        for (hack, key, title) in tables {
            let id = alloc::format!("HACK-{:04}", hack as u16);
            assert_eq!(key, id);
            let registered = entries.iter().find(|(name, _)| *name == id);
            assert_eq!(registered, Some(&(id.as_str(), title)));
        }
    }

    const JAPAN: Board = Board {
        overseas: false,
        ..Board::EARLY_NTSC
    };

    #[test]
    fn automatic_region_follows_the_game_and_a_choice_wins() {
        let mut settings = MdSettings::default();
        assert!(settings.region_is_automatic());
        assert_eq!(settings.load_board(), Board::EARLY_NTSC);
        assert_eq!(settings.label_context(MD_REGION_KEY, Some("auto")), None);
        for (detected, context) in [
            (CdRegion::Japan, "japan"),
            (CdRegion::Usa, "usa"),
            (CdRegion::Europe, "europe"),
        ] {
            settings.detect_region(Some(detected));
            assert_eq!(settings.cd_region(), Some(detected));
            assert_eq!(
                settings.label_context(MD_REGION_KEY, Some("auto")),
                Some(context)
            );
            assert_eq!(settings.label_context(MD_REGION_KEY, Some("usa")), None);
        }
        assert!(settings.load_board().pal, "Europe is the 50 Hz console");
        settings.select(MD_REGION_KEY, "japan").unwrap();
        assert!(!settings.region_is_automatic());
        assert_eq!(settings.load_board(), JAPAN);
    }

    /// Every pair an older settings file could hold builds the same board.
    #[test]
    fn older_region_values_keep_their_boards() {
        for (region, board, pal, overseas) in [
            ("ntsc", "early", false, true),
            ("pal", "early", true, true),
            ("ntsc", "early-japan", false, false),
            ("pal", "early-japan", true, false),
        ] {
            for mut settings in [MdSettings::default(), MdSettings::portable()] {
                settings.detect_region(Some(CdRegion::Japan));
                settings.select(MD_REGION_KEY, region).unwrap();
                settings.select(MD_BOARD_KEY, board).unwrap();
                assert_eq!(
                    settings.load_board(),
                    Board {
                        pal,
                        overseas,
                        ..Board::EARLY_NTSC
                    }
                );
            }
        }
    }

    #[test]
    fn a_session_board_reads_back_from_its_settings() {
        for pal in [false, true] {
            for overseas in [false, true] {
                for boot_tmss in [false, true] {
                    let board = Board {
                        pal,
                        overseas,
                        boot_tmss,
                        ..Board::EARLY_NTSC
                    };
                    let settings = MdSettings::new(board, MdOptions::default());
                    assert_eq!(settings.load_board(), board);
                }
            }
        }
    }

    #[test]
    fn l8_cd_region_selects_board_straps_and_preserves_other_choices() {
        let mut settings = MdSettings::default();
        settings.select("md_strict_video", "on").unwrap();
        settings.select(MD_BOARD_KEY, "domestic").unwrap();
        for (region, overseas, pal) in [
            (CdRegion::Japan, false, false),
            (CdRegion::Europe, true, true),
            (CdRegion::Usa, true, false),
        ] {
            settings.set_cd_region(region);
            let board = settings.load_board();
            assert_eq!((board.overseas, board.pal), (overseas, pal));
            assert_eq!(settings.cd_region(), Some(region));
            assert_eq!(settings.value("md_strict_video"), Some("on"));
        }
    }

    #[test]
    fn swap_eyes_defaults_off_and_switches_single_eye_views() {
        use top_core::sms::ShutterEye::{Left, Right};
        let mut settings =
            SmsSettings::new(top_core::sms::SmsBoard::Sms2ExportNtsc).with_glasses(true);
        assert_eq!(sms_swap_eyes_option().default, "off");
        assert_eq!(settings.value(SMS_SWAP_EYES_KEY), Some("off"));
        for (view, selected, other) in [("left", Left, Right), ("right", Right, Left)] {
            assert!(settings.set_swap_eyes("off"));
            assert!(settings.set_3d(view));
            assert!(settings.shows_eye(Some(selected)));
            assert!(!settings.shows_eye(Some(other)));
            assert!(settings.set_swap_eyes("on"));
            assert!(!settings.shows_eye(Some(selected)));
            assert!(settings.shows_eye(Some(other)));
            assert!(settings.shows_eye(None));
        }
        assert!(settings.set_3d("both"));
        assert!(settings.shows_eye(Some(Left)));
        assert!(settings.shows_eye(Some(Right)));
        assert!(settings.set_3d("left"));
        assert!(settings.set_glasses("off"));
        assert!(settings.shows_eye(Some(Left)));
        assert!(settings.shows_eye(Some(Right)));
    }

    #[test]
    fn explicit_sms_cartridge_board_overrides_caller_wiring() {
        let board = top_core::sms::SmsBoard::Sms2ExportNtsc;
        let wired = sms::BoardChoice::from_key("sms-sega").select(0x8000).board;
        let boot = |choice| {
            SmsSettings::new(board)
                .with_cartridge_board(sms::BoardChoice::from_key(choice))
                .load(
                    alloc::vec![0; 0x8000].into_boxed_slice(),
                    Some(wired),
                    None,
                    NonZeroU64::MIN,
                )
                .unwrap()
        };
        assert!(boot("auto").battery_save_filename().is_some());
        assert!(boot("sms-linear").battery_save_filename().is_none());
    }

    #[test]
    fn discrete_cartridge_notice_distinguishes_exception_default_and_override() {
        let settings = SmsSettings::new(top_core::sms::SmsBoard::Sg1000Ntsc);
        let identity = sms::PayloadIdentity {
            sha256: sms::sg_board_exceptions(sms::System::Sg1000)[0].sha256,
            bytes: 0x8000,
        };
        assert_eq!(
            settings.discrete_cartridge_notice(identity).as_deref(),
            Some(
                "Dahjee A. Board chosen by a compatibility exception (U-0530). ROM addressable through 32768 of 32768 bytes."
            )
        );
        assert_eq!(
            settings
                .with_cartridge_board(sms::BoardChoice::from_key("sg-linear"))
                .discrete_cartridge_notice(identity)
                .as_deref(),
            Some(
                "SG/SC linear. You chose this board. ROM addressable through 32768 of 32768 bytes."
            )
        );
        assert_eq!(
            SmsSettings::new(top_core::sms::SmsBoard::Sg1000Ntsc)
                .discrete_cartridge_notice(sms::PayloadIdentity {
                    sha256: [0; 32],
                    ..identity
                })
                .as_deref(),
            Some(
                "SG/SC linear. Inferred from the cartridge size. ROM addressable through 32768 of 32768 bytes."
            )
        );
    }

    #[test]
    fn registry_boot_hypotheses_default_on() {
        let sc = SmsSettings::new(top_core::sms::SmsBoard::Sc3000Ntsc);
        assert_eq!(sc.value("HACK-0017"), Some("on"));
        let sg = SmsSettings::new(top_core::sms::SmsBoard::Sg1000Ntsc);
        let hacks = |settings: &SmsSettings| {
            let schema = settings.schema().iter();
            schema.filter(|def| def.key.starts_with("HACK-")).count()
        };
        assert_eq!((hacks(&sc), hacks(&sg)), (1, 0));
    }

    #[test]
    fn only_the_32x_view_redraws_the_held_picture() {
        let md = MdSettings::default();
        assert!(md.redraws_held_picture(crate::S32X_VIDEO_VIEW_KEY));
        // The view is not a row of the schema: the desktop has a control for it.
        for row in md.schema() {
            assert!(!md.redraws_held_picture(&row.key), "{}", row.key);
        }
    }

    #[test]
    fn retired_adapter_keys_are_refused_without_changing_the_settings() {
        let mut md = MdSettings::default();
        md.add_s32x_hacks();
        let selected = md.selected.clone();
        for key in ["HACK-0018", "HACK-0019"] {
            assert_eq!(md.value(key), None);
            for value in ["on", "off"] {
                assert_eq!(md.select(key, value), Err(EventError::Unsupported));
            }
        }
        assert_eq!(md.selected, selected);
        // HACK-0027 is an enhancement, not a boot hypothesis.
        assert_eq!(md.value(X32_FAST_CARTRIDGE_ROM_KEY), Some("off"));
    }

    #[test]
    fn guns_settings_constructors_keep_all_option_vectors_aligned() {
        let system = System::power_on(
            Board::EARLY_NTSC,
            vec![0; 0x200].into(),
            Box::new([]),
            NonZeroU64::MIN,
        )
        .unwrap();
        let custom = Board {
            pal: true,
            boot_tmss: true,
            ..Board::EARLY_NTSC
        };
        for settings in [
            MdSettings::default(),
            MdSettings::new(Board::EARLY_NTSC, MdOptions::default()),
            MdSettings::new(
                custom,
                MdOptions {
                    strict_video: true,
                    ..MdOptions::default()
                },
            ),
            MdSettings::portable(),
            MdSettings::shared(custom, MdOptions::default(), Schema::Native),
            MdSettings::from_system(&system),
        ] {
            assert_eq!(settings.schema.len(), settings.selected.len());
            assert_eq!(settings.schema.len(), settings.active.len());
            for (index, definition) in settings.schema.iter().enumerate() {
                assert!(settings.selected[index] < definition.values.len());
                assert!(settings.active[index] < definition.values.len());
            }
            assert_eq!(settings.value(GUN_SHOT_MARKER_KEY), Some("off"));
        }
        let mut settings = MdSettings::default();
        assert_eq!(settings.value(RUN_AHEAD_KEY), Some("0"));
        settings.select(RUN_AHEAD_KEY, "0").unwrap();
        assert_eq!(settings.value(RUN_AHEAD_KEY), Some("0"));
        assert_eq!(
            settings.select(RUN_AHEAD_KEY, "2"),
            Err(EventError::Unsupported)
        );
        let report = settings.integrity("measured/1", MdOptions::DEFAULT_HACKS, false, false);
        assert!(
            report
                .options
                .iter()
                .any(|(key, value)| key == RUN_AHEAD_KEY && value == "0")
        );
    }

    #[test]
    fn a_hack_is_configuration_until_it_leaves_its_default() {
        use top_host_api::wire::EntryKind;

        let mut settings = MdSettings::default();
        settings.add_s32x_hacks();
        settings.add_xband_hack();
        let hacks: Vec<OptionDef> = settings
            .schema()
            .iter()
            .filter(|def| def.key.starts_with("HACK-"))
            .cloned()
            .collect();
        assert!(hacks.len() > 10);
        for def in &hacks {
            assert_eq!(
                def.enhancement,
                Some(EnhancementClass::MachineAltering),
                "{}",
                def.key
            );
            assert!(!def.allowed_in_integrity_mode(), "{}", def.key);
        }

        let mut report = settings.integrity("measured/1", MdOptions::DEFAULT_HACKS, false, false);
        for changed in [None, Some("HACK-0001")] {
            if let Some(changed) = changed {
                let row = report.options.iter_mut().find(|(key, _)| key == changed);
                let (_, value) = row.unwrap();
                *value = if value == "on" { "off" } else { "on" }.into();
            }
            let entries = top_host_api::entry_list(settings.schema(), &report);
            for def in &hacks {
                let entry = entries.iter().find(|entry| entry.id == def.key).unwrap();
                let away = changed == Some(def.key.as_str());
                assert_eq!(entry.kind, EntryKind::Hack);
                assert_eq!(entry.default, !away, "{}", def.key);
                assert_eq!(
                    entry.class,
                    if away {
                        EnhancementClass::MachineAltering
                    } else {
                        EnhancementClass::Configuration
                    },
                    "{}",
                    def.key
                );
            }
        }
    }

    #[test]
    fn guns_default_session_runs_its_first_field_with_run_ahead_off() {
        use top_host_api::{
            CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
        };
        struct Discard;
        impl top_host_api::AudioSink for Discard {
            fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
        }
        impl top_host_api::EffectSink for Discard {
            fn stage(&mut self, _: top_host_api::Effect) {}
        }
        let mut rom = [0; 0x204];
        rom[..4].copy_from_slice(&0x00ff_f000_u32.to_be_bytes());
        rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
        rom[0x200..].copy_from_slice(&[0x4e, 0x71, 0x60, 0xfc]); // NOP; BRA back to NOP.
        let mut session = MdSettings::default()
            .load(&rom, Format::Raw, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        assert_eq!(session.settings.value(RUN_AHEAD_KEY), Some("0"));
        assert_eq!(session.run_ahead_depth(), None);
        assert_eq!(
            session.run_frame(
                RunControl {
                    video: false,
                    audio: false,
                    audio_never_needed: true,
                    phase: ExecutionPhase::Retained,
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut Discard,
                    effects: &mut Discard
                }
            ),
            RunOutcome::FrameDone
        );
    }

    #[test]
    fn guns_are_port_two_devices_and_plain_lightgun_selects_menacer() {
        let rom = [0; 0x200];
        let settings = MdSettings::default();
        assert_eq!(settings.value(GUN_SHOT_MARKER_KEY), Some("off"));
        let mut session = settings
            .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        assert_eq!(session.devices(0).len(), PADS.len());
        assert_eq!(session.devices(1).len(), PORT_TWO.len());
        assert_eq!(session.set_device(0, 260), Err(ControlError::Unsupported));
        session.set_device(1, 4).unwrap();
        assert_eq!(session.device(1), Some(260));
        assert_eq!(session.settings.value("md_pad_2"), Some("menacer"));
        session.set_device(1, 772).unwrap();
        assert_eq!(session.settings.value("md_pad_2"), Some("justifiers"));
    }

    #[test]
    fn ea_adapter_occupies_both_ports_and_unplugs_at_the_same_cut() {
        use top_host_api::{CoreSession, HostEvent, HostEventKind};
        let mut session = MdSettings::default()
            .load(&[0; 512], Format::Raw, Box::default(), &[], NonZeroU64::MIN)
            .unwrap();
        let cut = session.cut();
        session.set_device(0, MD_TEAM_PLAYER).unwrap();
        session.set_device(1, MD_EA_TAP).unwrap();
        assert_eq!(
            [session.device(0), session.device(1)],
            [Some(0), Some(MD_EA_TAP)]
        );
        session
            .push_event(HostEvent {
                at: Some(cut),
                kind: HostEventKind::TapPad {
                    port: 1,
                    socket: 3,
                    ea: true,
                    buttons: 1,
                },
            })
            .unwrap();
        session.set_device(1, MD_MEGA_MOUSE).unwrap();
        assert_eq!(session.cut(), cut);
        assert_eq!(
            [session.device(0), session.device(1)],
            [Some(MD_TEAM_PLAYER), Some(MD_MEGA_MOUSE)]
        );
    }

    #[test]
    fn mouse_keyboard_selection_round_trips_on_both_ports_and_identity() {
        let rom = [0; 0x200];
        for (value, device) in [
            ("sega-mouse", MD_SEGA_MOUSE),
            ("mega-mouse", MD_MEGA_MOUSE),
            ("team-player", MD_TEAM_PLAYER),
            ("ten-key", MD_TEN_KEY),
            ("ps2-low", MD_PS2_LOW),
            ("ps2-high", MD_PS2_HIGH),
            ("activator", MD_ACTIVATOR),
            ("saturn-keyboard", MD_SATURN_KEYBOARD),
        ] {
            for (port, key) in PAD_KEYS.into_iter().enumerate() {
                let mut settings = MdSettings::default();
                settings.select(key, value).unwrap();
                let mut session = settings
                    .load(&rom, Format::Raw, Box::new([]), &[], NonZeroU64::MIN)
                    .unwrap();
                assert_eq!(session.settings().value(key), Some(value));
                let port = u32::try_from(port).unwrap();
                assert_eq!(session.device(port), Some(device));
                assert!(session.devices(port).iter().any(|entry| entry.id == device));
                session.set_device(port, 257).unwrap();
                session.set_device(port, device).unwrap();
                assert_eq!(session.settings().value(key), Some(value));
                assert_eq!(session.device(port), Some(device));
                let report = session.settings.integrity(
                    "measured/1",
                    MdOptions::DEFAULT_HACKS,
                    false,
                    false,
                );
                assert!(report.options.iter().any(|(k, v)| k == key && v == value));
            }
        }
    }

    #[test]
    fn keyboard_capacity_accounts_for_attachments_and_pending_keys() {
        use top_host_api::{CoreSession, HostEvent, HostEventKind};
        let rom = [0; 0x200];
        let mut session = MdSettings::default()
            .load(&rom, Format::Raw, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        for port in 0..2 {
            assert_eq!(session.keyboard_capacity(port), 0);
            session.set_device(port, MD_SATURN_KEYBOARD).unwrap();
            assert_eq!(session.keyboard_capacity(port), 16);
            for i in 0..16 {
                session
                    .push_event(HostEvent {
                        at: None,
                        kind: HostEventKind::SaturnKey {
                            port,
                            code: 0x1c,
                            down: i % 2 == 0,
                        },
                    })
                    .unwrap();
                assert_eq!(session.keyboard_capacity(port), 15 - i);
            }
        }
        let mut full = MdSettings::default()
            .load(&rom, Format::Raw, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        full.set_device(0, MD_SATURN_KEYBOARD).unwrap();
        for _ in 0..63 {
            full.push_event(HostEvent {
                at: None,
                kind: HostEventKind::SaturnLeds { port: 0, locks: 0 },
            })
            .unwrap();
        }
        assert_eq!(full.keyboard_capacity(0), 0);
    }

    #[test]
    fn disabled_save_hardware_does_not_import_an_existing_save() {
        let mut rom = [0; 0x200];
        rom[0x1b0..0x1b2].copy_from_slice(b"FL");
        let session = MdSettings::default()
            .load_with_save(
                &rom,
                Format::Raw,
                Box::new([]),
                &[],
                NonZeroU64::MIN,
                Some(&[0x42; 128]),
            )
            .unwrap();
        assert!(session.system.export_save().unwrap().is_empty());
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 session (ADR-0020, "Storage" and "Output and pacing").
//!
//! `NativeSession` predicts a field length and sizes its capture for it. A
//! 2600 program decides where a field ends by writing VSYNC, so the length is
//! unknown until the board detects the cut. This session therefore owns its
//! capture storage, sized for the longest admitted field (675 wraps), and
//! hands each detected field to a presentation step that turns it into one
//! 160-wide picture.
//!
//! The session is the only layer that knows about:
//!
//! - **time at rest.** Every call to [`CoreSession::run_frame`] ends at a
//!   detected field cut. A rewind checkpoint, a run-ahead prediction, a
//!   File or positional state and an EEPROM confirmation are all taken at
//!   those cuts.
//! - **durable media.** The `SaveKey`/`AtariVox` image reaches storage only
//!   from a confirmed retained field, never from a speculative or rewound
//!   one (ADR-0020, "Power, input and identity").
//! - **final presentation.** Palette, window, phosphor and aspect never touch
//!   machine state and are admitted under every integrity claim.
//! - **live controllers.** A device change is a timestamped
//!   [`HostEventKind::AtariAttach`], never a rebuild (owner rule: a controller
//!   swap needs no restart).

use alloc::{boxed::Box, format, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use sha2::{Digest as _, Sha256};
use top_core::{
    Play, Slot, System,
    a2600::{
        A2600, A2600Ext, A2600FileTools, A2600StateExt, BootBanks, Config, Controller, EEPROM_LEN,
        FrameWorkspace, MAX_FIELD_TICKS, Machine, PowerOnError, Scheme, TapeMedia, VideoStandard,
    },
    av::{self, Field, FieldWriter, PixelCode, SourceLine, SourceSpan},
};
use top_host_api::{
    AddressSpace, AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, DebugError,
    DeviceControls, DeviceInput, DevicePath, Effect, EffectKind, EnhancementClass, EventError,
    ExecutionPhase, FieldInfo, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport,
    LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, Message, MessageLevel,
    MessageTarget, MessageType, OptionCategory, OptionDef, OptionSet, OptionValue, PixelFormat,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, SourceId,
    StateContext, StateError, StateSink, StateSource, StateToken, TapeKey, TapeStatus, Time,
    VideoOut,
};
use top_state::{HashCache, Scratch, StateHash};

use crate::{
    FrameDigests, IntegrityClaim, MediumIdentity, Pcm, SaveWrite, VerifyGate, VerifyHold, WriteAck,
    persistence::SaveRam,
    state::{file_error, positional_error},
    submit_a2600_input,
    system::stopped,
    verify::{check_fed, check_live_event, check_live_port, check_vacant, port_error},
};

mod chips;
#[cfg(test)]
mod chips_tests;
mod controls;
mod debug;
mod launch;
mod present;
mod render;
mod source;
#[cfg(test)]
mod tests;
mod timeline;

pub use controls::{A2600_PADDLE_PAIR, A2600_PLAYER_ONE_SECOND, A2600_PLAYER_TWO_PAIR};
pub use launch::{A2600Facts, a2600_settings};
use present::{AutoCrop, Grid, Phosphor, Picture, WIDTH};
pub use present::{Crop, Layout, Persistence, Window};
use render::DebugRender;

/// Stable option keys shared by the desktop and any other host.
pub const A2600_PALETTE_KEY: &str = "a2600_palette";
pub const A2600_WINDOW_KEY: &str = "a2600_window";
pub const A2600_PHOSPHOR_KEY: &str = "a2600_phosphor";
pub const A2600_ASPECT_KEY: &str = "a2600_aspect";
pub const A2600_RUN_AHEAD_KEY: &str = "a2600_run_ahead";
/// Stable device codes of the jacks, as `PortSet::device` reports them.
pub const A2600_JOYSTICK: u32 = 1;
pub const A2600_PADDLES: u32 = 2;
pub const A2600_DRIVING: u32 = 3;
pub const A2600_KEYPAD: u32 = 4;
pub const A2600_BOOSTER_GRIP: u32 = 5;
pub const A2600_MEGA_DRIVE_PAD: u32 = 6;
pub const A2600_JOYSTICK_2B: u32 = 7;
pub const A2600_TRACKBALL: u32 = 10;
pub const A2600_ATARI_MOUSE: u32 = 11;
pub const A2600_AMIGA_MOUSE: u32 = 12;
pub const A2600_COMPUMATE: u32 = 13;
pub const A2600_MINDLINK: u32 = 14;
pub const A2600_LIGHT_GUN: u32 = 15;
/// The device in each jack. Live: a change is a timestamped attach.
pub const A2600_PORT_KEYS: [&str; 2] = ["a2600_port_1", "a2600_port_2"];
/// The television standard of the console, or `auto` for the catalogue's.
/// Read at power-on only.
pub const A2600_STANDARD_KEY: &str = "a2600_standard";
/// How undefined power-on bank selection is chosen. Read at power-on only.
pub const A2600_POWER_ON_KEY: &str = "a2600_power_on";
/// Whether a Supercharger starts a game without running the BIOS loader and
/// its tape (`on`) or loads it as the console does (`off`). Read at power-on
/// only: it is part of the state identity.
pub const A2600_FAST_LOAD_KEY: &str = "a2600_fast_load";
/// Whether an ELF cartridge runs each Arm instruction in one cycle at 300 MHz
/// (`on`) or at the 168 MHz clock of the hardware (`off`). Read at power-on
/// only: it is part of the state identity when on.
pub const A2600_ELF_FAST_KEY: &str = "a2600_elf_fast";

/// The cut convention recorded in movies and the netplay handshake for the
/// first-detected-boundary rule (ADR-0020, "Amendment to ADR-0005 §2.1").
pub const A2600_FRAME_CUT: u8 = 2;

const PCM_RATE: Ratio = ratio(48_000, 1);
const CONSOLE_AREA: &str = "video";
/// Stereo pairs a field can produce: `ceil(6,925,500 × 48,000 / 159,610,272)`
/// at the slowest scheduled rate, with room for the retained and provisional
/// halves of a split field (ADR-0020, "Storage").
const PCM_PAIRS: usize = 2_083 * 2;
/// Line fragments, including the split ends, of the longest field.
const LINES: usize = 676;
/// One code per colour clock of the 675 wraps the detector admits.
const CODES: usize = 153_900;
const EEPROM_SPACE: AddressSpace = AddressSpace(u32::from_be_bytes(*b"EEPR"));

const CLAIM_STANDARD: &str = "A forced television standard is a machine-altering option and is refused under Hardcore, Ranked and Verify.";
const CLAIM_CHEATS: &str =
    "Cheats are machine-altering and are refused under Hardcore, Ranked and Verify.";
const CLAIM_REVISION: &str = "Only the stock TIA revision can claim Hardcore, Ranked or Verify.";
const CLAIM_RENDER: &str =
    "The debug render is informed presentation and is refused under Hardcore, Ranked and Verify.";
const CLAIM_BOOT_BANKS: &str = "Seeded boot banks randomise cartridge state and are refused under Hardcore, Ranked and Verify.";
const CLAIM_FAST_LOAD: &str = "The Supercharger fast load replaces the BIOS loader and is refused under Hardcore, Ranked and Verify.";
const CLAIM_ELF_FAST: &str = "The ELF fast Arm profile replaces the 168 MHz hardware clock and is refused under Hardcore, Ranked and Verify.";

/// Devices a jack can host, in menu order: the stable controller code, the
/// option value a host stores and the label it shows.
const DEVICES: [(Controller, &str, &str); 16] = [
    (Controller::Disconnected, "none", "Nothing"),
    (Controller::Joystick, "joystick", "Joystick"),
    (Controller::Paddles, "paddles", "Paddles"),
    (Controller::Driving, "driving", "Driving controller"),
    (Controller::Keypad, "keypad", "Keypad"),
    (Controller::BoosterGrip, "booster-grip", "Booster Grip"),
    (Controller::SegaPad, "mega-drive-pad", "Mega Drive pad"),
    (Controller::Joy2BPlus, "joystick-2b", "Joystick 2B+"),
    (Controller::Trackball, "trackball", "Trak-Ball"),
    (Controller::AtariMouse, "atari-mouse", "Atari mouse"),
    (Controller::AmigaMouse, "amiga-mouse", "Amiga mouse"),
    (Controller::CompuMate, "compumate", "CompuMate keyboard"),
    (Controller::MindLink, "mindlink", "MindLink"),
    (Controller::LightGun, "lightgun", "XG-1 light gun"),
    (Controller::SaveKey, "savekey", "SaveKey"),
    (Controller::AtariVox, "atarivox", "AtariVox"),
];

/// The controller a stored `a2600_port_*` option value names.
#[must_use]
pub fn a2600_controller_choice(value: &str) -> Option<Controller> {
    DEVICES
        .iter()
        .find(|&&(_, key, _)| key == value)
        .map(|&(controller, ..)| controller)
}

/// The option value of a controller, as `a2600_port_*` stores it.
#[must_use]
pub fn a2600_controller_value(controller: Controller) -> Option<&'static str> {
    DEVICES
        .iter()
        .find(|&&(candidate, ..)| candidate == controller)
        .map(|&(_, key, _)| key)
}

fn port_choice(key: &str, value: &str) -> Option<(u32, u32)> {
    let port = A2600_PORT_KEYS.iter().position(|&k| k == key)?;
    let controller = a2600_controller_choice(value)?;
    Some((u32::try_from(port).ok()?, u32::from(controller.code())))
}

/// The console switches as the machine reads them at a cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Five independent switches.
pub struct ConsoleSwitches {
    /// Game Reset is held down.
    pub reset: bool,
    /// Select is held down.
    pub select: bool,
    /// TV Type is Color. On a SECAM console the switch has no effect.
    pub colour: bool,
    /// Left and right difficulty: true is position A.
    pub difficulty_a: [bool; 2],
    /// Whether the TV Type switch changes anything on this console.
    pub colour_wired: bool,
}

const fn is_eeprom(controller: Controller) -> bool {
    matches!(controller, Controller::SaveKey | Controller::AtariVox)
}

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// How the picture is shaped for the host. Never part of machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Aspect {
    /// 4:3 television.
    Tv,
    /// 1:1 pixels of the cropped 160-wide picture.
    Square,
}

/// Everything a session needs at power-on besides the cartridge bytes.
#[derive(Clone, Copy, Debug)]
pub struct A2600Settings {
    /// Machine configuration. Part of the state identity.
    pub config: Config,
    /// A calibrated absolute crop from the catalogue. See
    /// [`Window::from_catalogue`].
    pub catalogue_window: Option<Window>,
    /// Display layout class, by standard when absent.
    pub layout: Option<Layout>,
    /// Palette override, by standard when absent.
    pub palette: Option<VideoStandard>,
    /// How the window is chosen.
    pub crop: Crop,
    pub phosphor: Persistence,
    pub aspect: Aspect,
    /// The standard was forced away from the catalogue's for an identified
    /// title: machine-altering (ADR-0020, "Options and claims").
    pub forced_standard: bool,
    /// ROM cheat patches were applied to the image before power-on (see
    /// [`apply_a2600_rom_patches`]). Machine-altering, like a RAM cheat.
    /// A launcher sets it through [`Self::patch_rom`], which patches and
    /// records in one step so the two cannot drift apart.
    pub patched_rom: bool,
    /// The jack, from 0, whose second paddle is the one of player one, for a game
    /// that does not give them a first paddle. Only the default mapping of the
    /// host follows it ([`PortSet::binding_hints`]).
    pub player_one_second: Option<usize>,
}

impl A2600Settings {
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            config,
            catalogue_window: None,
            layout: None,
            palette: None,
            crop: Crop::Auto,
            phosphor: Persistence::Off,
            aspect: Aspect::Tv,
            forced_standard: false,
            patched_rom: false,
            player_one_second: None,
        }
    }

    /// Apply ROM cheat patches to the cartridge `image` that is about to
    /// power on, and record that the machine's content was altered when any
    /// byte changed. Returns how many bytes changed.
    ///
    /// This is the one place a launcher patches an image: a launcher that
    /// called [`apply_a2600_rom_patches`] and forgot [`Self::patched_rom`]
    /// would report clean integrity for a patched game. A patch that changes
    /// nothing leaves the flag as it was. Call it before the session is built.
    pub fn patch_rom(&mut self, image: &mut [u8], patches: &top_cheats::Patches) -> usize {
        let changed = apply_a2600_rom_patches(image, patches);
        self.patched_rom |= changed != 0;
        changed
    }

    const fn layout(&self) -> Layout {
        match self.layout {
            Some(layout) => layout,
            None => Layout::for_standard(self.config.standard),
        }
    }

    const fn palette(&self) -> VideoStandard {
        match self.palette {
            Some(standard) => standard,
            None => self.config.standard,
        }
    }
}

struct ReplayMedia {
    role: &'static str,
    medium: MediumIdentity,
    firmware: Option<MediumIdentity>,
    tape_kind: Option<u8>,
    initial_eeprom: Option<Vec<u8>>,
}

struct Arenas {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Arenas {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); LINES],
            spans: vec![SourceSpan::default(); CODES],
            codes: vec![PixelCode(0); CODES],
        }
    }
}

pub(crate) struct States {
    scratch: Scratch<Machine>,
    rewind:
        Option<crate::history::History<Machine, crate::hosted_rewind::StoredPicture<FieldInfo>>>,
    hash: Option<HashCache>,
    file: Option<A2600FileTools>,
    bytes: Vec<u8>,
}

impl States {
    fn new(system: &System<A2600>) -> Self {
        Self {
            scratch: system.state_scratch(),
            rewind: None,
            hash: None,
            file: None,
            bytes: Vec::new(),
        }
    }
}

struct Shown {
    picture: Picture,
    info: Option<FieldInfo>,
}

impl Shown {
    const fn new() -> Self {
        Self {
            picture: Picture::new(),
            info: None,
        }
    }
}

struct Prediction {
    slot: Slot<Machine>,
    shown: Shown,
}

/// The Atari 2600 session.
#[allow(clippy::struct_excessive_bools)]
pub struct A2600Session {
    pub(crate) system: System<A2600>,
    pub(crate) states: Box<States>,
    recovery: Box<Slot<Machine>>,
    equality: Box<Slot<Machine>>,
    arenas: Box<Arenas>,
    grid: Box<Grid>,
    /// The grid holds a predicted field, not the retained one.
    grid_predicted: bool,
    pcm: Pcm,
    shown: Shown,
    phosphor: Phosphor,
    auto_crop: AutoCrop,
    prediction: Option<Box<Prediction>>,
    run_ahead: Option<NonZeroU8>,
    digests: Option<FrameDigests>,
    /// Header of the last completed field, for the runtime's cadence window.
    /// Runtime metadata only: it is not machine state and never saved.
    last_field: Option<FieldInfo>,
    saves: Option<SaveRam>,
    eeprom_detached: bool,
    eeprom_notice: bool,
    speculative: bool,
    settings: A2600Settings,
    replay: ReplayMedia,
    claim: Option<IntegrityClaim>,
    cold_boot_invalidated: bool,
    /// Devices after an attach queued at this edge. The machine applies the
    /// attach when it runs, but a sample queued behind it must already be for
    /// the new device.
    pending_attach: Option<(u64, [Controller; 2])>,
    /// The jacks whose paddles have a place from the host or from a state.
    paddles_placed: [bool; 2],
    cheats_active: bool,
    cheats: top_cheats::Patches,
    /// Rules and steps of the debugger.
    debug: Box<crate::debug::a2600::A2600Debugger>,
    /// The debug render, while it is on. A parallel observation frame.
    render: Option<Box<DebugRender>>,
    /// The retained prefix of a field that a debugger stop interrupted.
    partial: Option<debug::Partial>,
    option_categories: Vec<OptionCategory>,
    option_defs: Vec<OptionDef>,
    devices: [Vec<PortDevice>; 2],
    info: CoreInfo,
    caps: SessionCaps,
}

impl A2600Session {
    /// Power on a console with an explicitly resolved cartridge scheme.
    /// `eeprom` is the confirmed 32 KiB `SaveKey`/`AtariVox` image of the
    /// shared per-profile store, or `None` for a blank one (erased to $FF).
    /// The caller assigns a distinct instance ID to each live machine lineage.
    ///
    /// # Errors
    /// Refuses unsupported schemes, malformed images and invalid port or
    /// EEPROM configurations.
    pub fn new(
        settings: A2600Settings,
        rom: Box<[u8]>,
        eeprom: Option<Box<[u8]>>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        let initial = eeprom
            .as_deref()
            .map_or_else(|| vec![0xff; EEPROM_LEN], <[u8]>::to_vec);
        let system = System::a2600_power_on_with_eeprom(settings.config, rom, eeprom, instance)?;
        Ok(Self::from_cartridge(settings, system, &initial))
    }

    /// The caller has powered a cartridge board, standalone or in a host.
    pub(crate) fn from_cartridge(
        settings: A2600Settings,
        system: System<A2600>,
        initial: &[u8],
    ) -> Self {
        let medium = system.machine().medium();
        let replay = ReplayMedia {
            role: "cartridge",
            medium: MediumIdentity {
                sha256: medium.hash,
                bytes: medium.len,
            },
            firmware: None,
            tape_kind: None,
            initial_eeprom: initial
                .iter()
                .any(|&byte| byte != 0xff)
                .then(|| initial.to_vec()),
        };
        Self::with_system(settings, system, initial, replay)
    }

    /// Power on a Supercharger console with its cassette and BIOS. The BIOS
    /// must already have been identified against the firmware catalogue. The
    /// deck starts stopped: press Play with [`MediaControl::tape_key`].
    ///
    /// # Errors
    /// Refuses a configuration for another scheme, a BIOS of the wrong size
    /// and a cassette that cannot be built.
    pub fn new_supercharger(
        settings: A2600Settings,
        tape: &TapeMedia,
        bios: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        let tape_bytes = tape.bytes();
        let replay = ReplayMedia {
            role: "tape",
            medium: MediumIdentity {
                sha256: Sha256::digest(tape_bytes).into(),
                bytes: tape_bytes.len() as u64,
            },
            firmware: Some(MediumIdentity {
                sha256: Sha256::digest(&bios).into(),
                bytes: bios.len() as u64,
            }),
            tape_kind: Some(tape.kind()),
            initial_eeprom: None,
        };
        let system = System::a2600_power_on_supercharger(settings.config, tape, bios, instance)?;
        Ok(Self::with_system(
            settings,
            system,
            &vec![0xff; EEPROM_LEN],
            replay,
        ))
    }

    fn with_system(
        settings: A2600Settings,
        system: System<A2600>,
        initial: &[u8],
        replay: ReplayMedia,
    ) -> Self {
        let saves = settings
            .config
            .has_eeprom_slot()
            .then(|| SaveRam::new(initial));
        let (option_categories, option_defs) = option_schema();
        let mut devices = [Vec::new(), Vec::new()];
        for (port, list) in devices.iter_mut().enumerate() {
            *list = DEVICES
                .iter()
                .filter(|(controller, ..)| {
                    !is_eeprom(*controller) || (port == 1 && settings.config.has_eeprom_slot())
                })
                .map(|&(controller, _, label)| PortDevice {
                    id: u32::from(controller.code()),
                    label: label.into(),
                })
                .collect();
        }
        let layout = settings.layout();
        Self {
            states: Box::new(States::new(&system)),
            recovery: Box::new(system.slot()),
            equality: Box::new(system.slot()),
            arenas: Box::new(Arenas::new()),
            grid: Box::new(Grid::new()),
            grid_predicted: false,
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(PCM_PAIRS),
                complete: true,
            },
            shown: Shown::new(),
            phosphor: Phosphor::new(settings.phosphor),
            auto_crop: AutoCrop::new(layout.window()),
            prediction: None,
            run_ahead: None,
            digests: None,
            last_field: None,
            saves,
            eeprom_detached: false,
            eeprom_notice: false,
            speculative: false,
            replay,
            claim: None,
            cold_boot_invalidated: false,
            pending_attach: None,
            paddles_placed: [false; 2],
            cheats_active: settings.patched_rom,
            cheats: top_cheats::Patches::new(),
            debug: Box::new(crate::debug::a2600::A2600Debugger::new()),
            render: None,
            partial: None,
            option_categories,
            option_defs,
            devices,
            info: CoreInfo {
                name: "TopEmu · Atari 2600".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Atari 2600".into()],
                content_types: vec!["cartridge".into()],
            },
            caps: SessionCaps {
                probe: true,
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            system,
            settings,
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn settings(&self) -> &A2600Settings {
        &self.settings
    }

    /// Compatibility epoch of the machine's saved state.
    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    /// Digest of the machine's saved-state schema.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// The primary medium's manifest role and digest (`"cartridge"` or `"tape"`).
    #[must_use]
    pub const fn medium_identity(&self) -> (&'static str, MediumIdentity) {
        (self.replay.role, self.replay.medium)
    }

    /// The Supercharger BIOS digest, if powered on as a Supercharger.
    #[must_use]
    pub const fn firmware_identity(&self) -> Option<MediumIdentity> {
        self.replay.firmware
    }

    /// The Supercharger cassette format tag, if powered on as a Supercharger.
    #[must_use]
    pub const fn tape_kind(&self) -> Option<u8> {
        self.replay.tape_kind
    }

    /// The non-pristine EEPROM bytes supplied at power-on, if any.
    #[must_use]
    pub fn initial_eeprom(&self) -> Option<&[u8]> {
        self.replay.initial_eeprom.as_deref()
    }

    /// Scheduled ticks per second of the resolved console.
    #[must_use]
    pub const fn ticks_per_second(&self) -> u64 {
        self.settings.config.ticks_per_second()
    }

    /// Nominal length of one field of the resolved display format, in
    /// scheduled ticks, and the distance the fixed-vsync cadence window
    /// accepts around it, just under half a line (ADR-0020, output and pacing).
    #[must_use]
    pub const fn fixed_vsync_field(&self) -> (u64, u64) {
        let line = top_core::a2600::LINE_TICKS;
        (line * self.settings.layout().lines(), line / 2 - 1)
    }

    /// Hand over the header of the field completed since the last call.
    /// Absent after a stopped run, a load or when already taken.
    pub const fn take_last_field(&mut self) -> Option<FieldInfo> {
        self.last_field.take()
    }

    /// Digests of the last complete field. Absent for an incomplete or failed run.
    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// The controllers plugged in at the current cut.
    #[must_use]
    pub fn controllers(&self) -> [Controller; 2] {
        match self.pending_attach {
            Some((edge, controllers)) if edge == self.system.cut().edge => controllers,
            _ => self.system.a2600_controllers(),
        }
    }

    /// The console switches at the current cut.
    #[must_use]
    pub fn console_switches(&self) -> ConsoleSwitches {
        let pins = self.system.a2600_switch_pins();
        ConsoleSwitches {
            reset: pins & 0x01 == 0,
            select: pins & 0x02 == 0,
            colour: pins & 0x08 != 0,
            difficulty_a: [pins & 0x40 != 0, pins & 0x80 != 0],
            colour_wired: self.settings.config.standard != VideoStandard::Secam,
        }
    }

    /// The window the next picture will show.
    #[must_use]
    pub fn window(&self) -> Window {
        match self.settings.crop {
            Crop::User(window) => window,
            Crop::Layout(layout) => layout.window(),
            Crop::Auto => self
                .settings
                .catalogue_window
                .filter(|window| window.valid())
                .unwrap_or_else(|| self.auto_crop.window()),
        }
    }

    /// Replace the window with an absolute user crop, or hand the choice back
    /// to the layout and auto-detection with `None`.
    ///
    /// # Errors
    /// Refuses a window that is empty or taller than a picture can be.
    pub fn set_user_crop(&mut self, window: Option<Window>) -> Result<(), ControlError> {
        match window {
            Some(window) if !window.valid() => return Err(ControlError::Invalid),
            Some(window) => self.settings.crop = Crop::User(window),
            None => self.settings.crop = Crop::Auto,
        }
        self.presentation_changed();
        Ok(())
    }

    fn presentation_changed(&mut self) {
        self.phosphor.invalidate();
        self.auto_crop.discontinuity();
        // After a prediction the grid holds the predicted field, so the
        // retained picture is left for the next field to replace.
        if self.shown.info.is_some() && !self.grid_predicted {
            self.repaint();
        }
    }

    /// The picture of the last retained field, repainted from the grid it
    /// was laid out on.
    fn repaint(&mut self) {
        let window = self.window();
        self.shown
            .picture
            .paint(&self.grid, window, self.settings.palette());
        self.phosphor.apply(&mut self.shown.picture);
    }

    /// The picture of the last retained field.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.frame(&self.shown)
    }

    fn frame<'a>(&self, shown: &'a Shown) -> Option<FrameRef<'a>> {
        let picture = &shown.picture;
        Some(FrameRef {
            pixels: picture.bytes(),
            width: picture.width,
            height: picture.height,
            pitch: picture.pitch(),
            format: PixelFormat::Xrgb8888,
            aspect: self.aspect(picture.height),
            field: Some(shown.info.as_ref()?),
        })
    }

    fn aspect(&self, height: u32) -> Ratio {
        match self.settings.aspect {
            Aspect::Tv => ratio(4, 3),
            Aspect::Square => ratio(WIDTH as u64, u64::from(height.max(1))),
        }
    }

    fn fps(&self) -> Ratio {
        let rate = self.settings.config.ticks_per_second();
        let lines = self.settings.layout().lines();
        let per_field = top_core::a2600::LINE_TICKS * lines;
        let divisor = gcd(rate, per_field);
        ratio(rate / divisor, per_field / divisor)
    }

    /// Select a run-ahead depth, or `None` to turn prediction off. A claim
    /// admits none, so a depth is ignored while one is active, as the
    /// `a2600_run_ahead` live option refuses it. Turning prediction off is
    /// always allowed.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) {
        if depth.is_some() && self.claim.is_some() {
            return;
        }
        self.run_ahead = depth;
        if depth.is_none() {
            self.prediction = None;
        }
    }

    /// The active run-ahead depth.
    #[must_use]
    pub const fn run_ahead(&self) -> Option<NonZeroU8> {
        self.run_ahead
    }

    /// Replace the session's enabled cheat patches. RAM patches write the
    /// console's RIOT RAM at the start of every field; ROM patches cannot be
    /// installed live (they change the cartridge image, see
    /// [`apply_a2600_rom_patches`]) and are dropped. Cheats are
    /// machine-altering: an active claim refuses them.
    pub fn set_cheats(&mut self, mut patches: top_cheats::Patches) -> top_cheats::Support {
        let support = top_cheats::Support {
            rom: false,
            ram: self.claim.is_none(),
        };
        patches.retain_supported(support);
        self.cheats_active = !patches.is_empty() || self.settings.patched_rom;
        self.cheats = patches;
        support
    }

    /// The enabled cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &top_cheats::Patches {
        &self.cheats
    }

    /// Whether a claim currently holds the session to stock behaviour.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.claim
    }

    /// Admit an ADR-0005 integrity claim.
    ///
    /// # Errors
    /// Refuses a machine-altering option or a non-stock configuration, and
    /// any timeline that did not start from a cold boot.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if self.settings.forced_standard {
            return Err(DebugError::IntegrityOption(CLAIM_STANDARD));
        }
        if self.cheats_active {
            return Err(DebugError::IntegrityOption(CLAIM_CHEATS));
        }
        if self.settings.config.revision != top_core::a2600::Revision::default() {
            return Err(DebugError::IntegrityOption(CLAIM_REVISION));
        }
        if self.settings.config.boot_banks == BootBanks::Seeded {
            return Err(DebugError::IntegrityOption(CLAIM_BOOT_BANKS));
        }
        if self.settings.config.fast_tape_load {
            return Err(DebugError::IntegrityOption(CLAIM_FAST_LOAD));
        }
        if self.settings.config.elf_fast {
            return Err(DebugError::IntegrityOption(CLAIM_ELF_FAST));
        }
        if self.render.is_some() {
            return Err(DebugError::IntegrityOption(CLAIM_RENDER));
        }
        if self.cold_boot_invalidated || self.cut().edge != 0 || self.outside_writes() != 0 {
            return Err(DebugError::IntegrityRequiresColdBoot);
        }
        crate::execution::admit_without_run_ahead(self, claim, |s| &mut s.run_ahead)?;
        self.claim = Some(claim);
        self.prediction = None;
        self.states.rewind = None;
        self.debug.clear();
        self.partial = None;
        Ok(())
    }

    pub const fn leave_integrity_claim(&mut self) {
        if self.claim.take().is_some() {
            self.cold_boot_invalidated = true;
        }
    }

    /// The durable EEPROM bytes the store holds, once every offered write was
    /// acknowledged.
    #[must_use]
    pub fn persisted_eeprom(&self) -> Option<&[u8]> {
        self.saves.as_ref().map(|saves| saves.persisted.as_slice())
    }

    /// The confirmed working image: the last bytes a retained field produced.
    #[must_use]
    pub fn confirmed_eeprom(&self) -> Option<&[u8]> {
        self.saves.as_ref().map(|saves| saves.confirmed.as_slice())
    }

    /// Whether this session no longer owns the shared EEPROM store, after a
    /// load or rewind that left the guest with different bytes.
    #[must_use]
    pub const fn eeprom_detached(&self) -> bool {
        self.eeprom_detached
    }

    /// The next write for the I/O worker, if the confirmed image differs
    /// from what the store holds.
    pub fn save_write(&mut self) -> Option<&SaveWrite> {
        if self.eeprom_detached {
            return None;
        }
        self.saves.as_mut()?.offer()
    }

    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.saves
            .as_mut()
            .is_some_and(|saves| saves.acknowledge(id, ack))
    }

    /// The detach notice, delivered even while the host is paused.
    pub fn take_eeprom_notice(&mut self) -> Option<Effect> {
        core::mem::take(&mut self.eeprom_notice).then(|| Effect {
            time: self.cut(),
            source: SourceId(0),
            ordinal: 0,
            kind: EffectKind::Message(Message {
                text: "The SaveKey is private to this session. Its progress is kept in savestates. Reopen the game to resume the shared store.".into(),
                duration_ms: 6_000,
                priority: 1,
                level: MessageLevel::Warn,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        })
    }

    /// After a load or rewind, stop writing the shared store if the guest's
    /// EEPROM no longer matches what this session confirmed.
    fn check_eeprom_branch(&mut self) {
        if self.saves.is_some()
            && !self.eeprom_detached
            && self.system.a2600_eeprom_dirty().is_some()
        {
            self.eeprom_detached = true;
            self.eeprom_notice = true;
        }
    }

    /// Acknowledge a retained field's EEPROM bytes to the core and the store.
    fn confirm_eeprom(&mut self) {
        if self.eeprom_detached || self.speculative {
            return;
        }
        let Some(saves) = &mut self.saves else { return };
        if let Some(bytes) = self.system.a2600_eeprom_dirty() {
            let bytes = bytes.to_vec();
            saves.confirm(&bytes);
            // A canonical retained cut always accepts the acknowledgement.
            let _ = self.system.a2600_confirm_eeprom(&bytes);
        }
    }

    /// A timeline change the picture and the votes cannot follow.
    pub(crate) fn restored_timeline(&mut self) {
        self.partial = None;
        self.debug.timeline_changed(self.system.cut());
        self.pending_attach = None;
        self.paddles_placed = [true; 2];
        self.digests = None;
        self.last_field = None;
        self.shown.info = None;
        self.speculative = false;
        self.pcm.first = u64::MAX;
        self.phosphor.invalidate();
        self.auto_crop.discontinuity();
        self.prediction = None;
        self.grid_predicted = true;
        if let Some(render) = &mut self.render {
            render.invalidate();
        }
        self.check_eeprom_branch();
    }

    fn advance_field(&mut self, ctl: RunControl, sink: &mut dyn AudioSink) -> RunOutcome {
        let cut = self.system.cut();
        let Some(horizon) = cut.edge.checked_add(MAX_FIELD_TICKS) else {
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        // A field that restarts here forgets the prefix of a stopped one.
        self.partial = None;
        self.speculative |= ctl.phase == ExecutionPhase::Speculative;
        apply_cheats(&mut self.system, &self.cheats);
        self.reassert_freezes();
        self.digests = None;
        self.shown.info = None;
        self.pcm.first = self.system.a2600_audio().next_frame;
        self.pcm.frames.clear();
        self.pcm.complete = true;
        let field = match play_staged(
            &mut self.system,
            (&mut *self.recovery, &mut *self.equality),
            &mut self.arenas,
            (&mut self.pcm, ctl.audio.then_some(sink)),
            self.render.as_mut().map(|render| &mut *render.tags),
            Time::md(horizon),
        ) {
            Ok(field) => field,
            Err(reason) => return RunOutcome::Stopped(reason),
        };
        let info = crate::project_info(field.info);
        self.last_field = Some(info);
        let laid_out = self.grid.load(&field);
        if let Some(render) = &mut self.render {
            render.load(&field);
        }
        self.grid_predicted = false;
        let vid2 = field.digest();
        self.complete_field(ctl, info, laid_out, vid2);
        RunOutcome::FrameDone
    }

    fn present(&mut self, info: FieldInfo, qualified: bool) {
        if self.settings.crop == Crop::Auto && self.settings.catalogue_window.is_none() {
            let candidate = qualified.then(|| self.grid.candidate()).flatten();
            self.auto_crop.observe(candidate);
        }
        let window = self.window();
        if self
            .shown
            .picture
            .paint(&self.grid, window, self.settings.palette())
        {
            self.phosphor.invalidate();
        }
        self.phosphor.apply(&mut self.shown.picture);
        self.shown.info = Some(info);
    }

    /// Run `depth` fields ahead on private storage and paint the last one,
    /// then put the live machine back. The phosphor and the crop votes are
    /// not continuous across a prediction, so both restart.
    fn predict(&mut self, depth: NonZeroU8) -> bool {
        let system = &self.system;
        let prediction = self.prediction.get_or_insert_with(|| {
            Box::new(Prediction {
                slot: system.slot(),
                shown: Shown::new(),
            })
        });
        if self.system.save(&mut prediction.slot).is_err() {
            return false;
        }
        prediction.shown.info = None;
        let mut complete = true;
        for lead in 1..=depth.get() {
            let cut = self.system.cut();
            let Some(horizon) = cut.edge.checked_add(MAX_FIELD_TICKS) else {
                complete = false;
                break;
            };
            apply_cheats(&mut self.system, &self.cheats);
            let Ok(field) = play_field(
                &mut self.system,
                (&mut *self.recovery, &mut *self.equality),
                &mut self.arenas,
                Time::md(horizon),
                &mut (),
            ) else {
                complete = false;
                break;
            };
            if lead == depth.get() {
                let info = crate::project_info(field.info);
                self.grid.load(&field);
                self.grid_predicted = true;
                prediction.shown.picture.paint(
                    &self.grid,
                    match self.settings.crop {
                        Crop::User(window) => window,
                        Crop::Layout(layout) => layout.window(),
                        Crop::Auto => self
                            .settings
                            .catalogue_window
                            .filter(|window| window.valid())
                            .unwrap_or_else(|| self.auto_crop.window()),
                    },
                    self.settings.palette(),
                );
                prediction.shown.info = Some(info);
            }
        }
        self.system
            .load(&mut prediction.slot)
            .expect("restore the retained A2600 prediction slot");
        self.phosphor.invalidate();
        self.auto_crop.discontinuity();
        complete
    }

    fn live_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        match key {
            A2600_PALETTE_KEY => {
                self.settings.palette = match value {
                    "auto" => None,
                    "ntsc" => Some(VideoStandard::Ntsc),
                    "pal" => Some(VideoStandard::Pal),
                    "secam" => Some(VideoStandard::Secam),
                    _ => return Err(EventError::Unsupported),
                };
            }
            A2600_WINDOW_KEY => {
                self.settings.crop = match value {
                    "auto" => Crop::Auto,
                    "layout-60" => Crop::Layout(Layout::Hz60),
                    "layout-50" => Crop::Layout(Layout::Hz50),
                    _ => return Err(EventError::Unsupported),
                };
            }
            A2600_PHOSPHOR_KEY => {
                self.settings.phosphor = match value {
                    "off" => Persistence::Off,
                    "low" => Persistence::Low,
                    "medium" => Persistence::Medium,
                    "high" => Persistence::High,
                    _ => return Err(EventError::Unsupported),
                };
                self.phosphor.set(self.settings.phosphor);
            }
            A2600_ASPECT_KEY => {
                self.settings.aspect = match value {
                    "tv" => Aspect::Tv,
                    "square" => Aspect::Square,
                    _ => return Err(EventError::Unsupported),
                };
            }
            key if A2600_PORT_KEYS.contains(&key) => {
                let (port, device) = port_choice(key, value).ok_or(EventError::Unsupported)?;
                return self.plug(port, device).map_err(|error| match error {
                    ControlError::Refused => EventError::Full,
                    _ => EventError::Unsupported,
                });
            }
            A2600_RUN_AHEAD_KEY => {
                if self.claim.is_some() {
                    return Err(EventError::Refused);
                }
                let depth = match value {
                    "0" => None,
                    "1" => NonZeroU8::new(1),
                    "2" => NonZeroU8::new(2),
                    _ => return Err(EventError::Unsupported),
                };
                self.set_run_ahead(depth);
                return Ok(());
            }
            // Part of the identity, fixed at power-on. A claim holds the session
            // to the setting it started with; without a claim the key is read at
            // the next power-on only.
            A2600_FAST_LOAD_KEY | A2600_ELF_FAST_KEY if self.claim.is_some() => {
                return Err(EventError::Refused);
            }
            _ => return Err(EventError::Unsupported),
        }
        self.presentation_changed();
        Ok(())
    }
}

/// Write one field of RAM cheats into the console's RIOT RAM.
///
/// A byte that changes bumps the core's `debug_epoch`. The debugger keys two
/// caches on it, the core's stop history and the mutation transcript head,
/// and both are also bound to a cut. A cheat writes at a field start, so what
/// it invalidates was already left behind by the cut. A run-ahead prediction
/// pokes the live machine and then restores it with `System::load`, which
/// bumps the epoch unconditionally: a write discarded with its prediction
/// leaves nothing stale that the restore had not.
fn apply_cheats(system: &mut System<A2600>, patches: &top_cheats::Patches) {
    struct Ram<'a>(&'a mut System<A2600>);
    impl top_cheats::Memory for Ram<'_> {
        fn write_byte(&mut self, address: u32, value: u8) {
            if let Ok(address) = u16::try_from(address) {
                self.0.a2600_poke_ram(address, value);
            }
        }

        // The console's RAM is byte-wide: a word patch applies whole or not
        // at all, and none is ever decoded for it.
        fn write_word(&mut self, _: u32, _: [u8; 2]) {}
    }
    if !patches.ram_is_empty() {
        top_cheats::apply_ram(top_cheats::System::Atari2600, patches, &mut Ram(system));
    }
}

/// Apply ROM patches (`OFFSET:VALUE`, an offset into the cartridge image) to
/// `image` before power-on and return how many bytes changed. A patch past
/// the end of the image changes nothing. The patched bytes are the content
/// the machine identity covers, so set [`A2600Settings::patched_rom`] when
/// this returns a non-zero count.
pub fn apply_a2600_rom_patches(image: &mut [u8], patches: &top_cheats::Patches) -> usize {
    if patches.rom_is_empty() {
        return 0;
    }
    let mut changed = 0;
    for (offset, byte) in image.iter_mut().enumerate() {
        if let Some(value) = u32::try_from(offset)
            .ok()
            .and_then(|offset| patches.rom_byte(offset, *byte))
            && value != *byte
        {
            *byte = value;
            changed += 1;
        }
    }
    changed
}

/// Run one detected field with Play through the sink that a stoppable run uses.
/// The returned field borrows the arenas.
fn play_staged<'a, 'p>(
    system: &mut System<A2600>,
    (recovery, equality): (&mut Slot<Machine>, &mut Slot<Machine>),
    arenas: &'a mut Arenas,
    (pcm, live): (&'p mut Pcm, Option<&'p mut dyn AudioSink>),
    tags: Option<&'p mut [PixelCode]>,
    horizon: Time,
) -> Result<Field<'a>, top_host_api::StopReason> {
    use top_core::RunOutcome::{DeviceStopped, Reached, UnknownHardware};
    let start = system.a2600_video_start();
    let from = system.cut();
    let mut staged = debug::Staged {
        video: FieldWriter::new(&mut arenas.lines, &mut arenas.spans, &mut arenas.codes),
        pcm,
        live,
        tags,
        pending: debug::PendingTags::default(),
    };
    let mut workspace = FrameWorkspace { recovery, equality };
    let run = system.run_frame_video(&mut Play, horizon, &mut workspace, &mut staged);
    let writer = staged.video;
    match (run.outcome, run.end) {
        (Reached(cut), Some(_)) if cut == system.cut() => Ok(start.finish(system, writer)),
        (DeviceStopped { cut, errors, .. }, _) => Err(crate::md::device_stop(cut, horizon, errors)),
        (UnknownHardware { cut, evidence }, _) => Err(top_host_api::StopReason {
            device_errors: vec![top_host_api::DeviceFault {
                source: SourceId(0),
                code: 0,
                diagnostics: vec![top_host_api::Diagnostic::Evidence(evidence)],
            }],
            ..stopped(cut, horizon)
        }),
        _ => Err(stopped(from, horizon)),
    }
}

/// Run one detected field with Play. The returned field borrows the arenas.
fn play_field<'a>(
    system: &mut System<A2600>,
    (recovery, equality): (&mut Slot<Machine>, &mut Slot<Machine>),
    arenas: &'a mut Arenas,
    horizon: Time,
    audio: &mut impl av::AudioSink,
) -> Result<Field<'a>, top_host_api::StopReason> {
    use top_core::RunOutcome::{DeviceStopped, Reached, UnknownHardware};
    let start = system.a2600_video_start();
    let from = system.cut();
    let mut writer = FieldWriter::new(&mut arenas.lines, &mut arenas.spans, &mut arenas.codes);
    let mut workspace = FrameWorkspace { recovery, equality };
    let run = system.run_frame_av(&mut Play, horizon, &mut workspace, &mut writer, audio);
    match (run.outcome, run.end) {
        (Reached(cut), Some(_)) if cut == system.cut() => Ok(start.finish(system, writer)),
        (DeviceStopped { cut, errors, .. }, _) => Err(crate::md::device_stop(cut, horizon, errors)),
        (UnknownHardware { cut, evidence }, _) => Err(top_host_api::StopReason {
            device_errors: vec![top_host_api::DeviceFault {
                source: SourceId(0),
                code: 0,
                diagnostics: vec![top_host_api::Diagnostic::Evidence(evidence)],
            }],
            ..stopped(cut, horizon)
        }),
        // A detected cut always arrives before the 675-wrap ceiling. Anything
        // else is a refused or broken run, not a field.
        _ => Err(stopped(from, horizon)),
    }
}

/// The options of a running session: the live display rows and the two jacks.
fn option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    a2600_option_schema(false)
}

/// The Atari 2600 option schema. A session offers the display rows. A desktop
/// host asks for all of them: the display rows, the two jacks, run-ahead and
/// the rows that are read when the console powers on.
#[must_use]
#[allow(clippy::too_many_lines)] // One table of rows, display then host.
pub fn a2600_option_schema(host: bool) -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let values = |list: &[(&str, &str)]| {
        list.iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect::<Vec<_>>()
    };
    let def = |area: &str,
               key: &str,
               label: &str,
               description: &str,
               list: &[(&str, &str)],
               default: &str| {
        OptionDef {
            key: key.into(),
            label: label.into(),
            description: description.into(),
            category: Some(area.into()),
            values: values(list),
            default: default.into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        }
    };
    let display =
        |key: &str, label: &str, description: &str, list: &[(&str, &str)], default: &str| {
            def(CONSOLE_AREA, key, label, description, list, default)
        };
    let mut categories = vec![OptionCategory {
        key: CONSOLE_AREA.into(),
        label: "Video".into(),
        description:
            "Atari 2600 palette, visible window, phosphor and aspect. None of them changes the machine.".into(),
    }];
    let mut defs = vec![
        display(
            A2600_PALETTE_KEY,
            "Palette",
            "Color table used to show the TIA's color codes.",
            &[
                ("auto", "Console standard"),
                ("ntsc", "NTSC"),
                ("pal", "PAL"),
                ("secam", "SECAM"),
            ],
            "auto",
        ),
        display(
            A2600_WINDOW_KEY,
            "Visible window",
            "Which scan lines the picture shows. Auto uses the catalogue crop, then the picture's own extent.",
            &[
                ("auto", "Automatic"),
                ("layout-60", "60 Hz layout"),
                ("layout-50", "50 Hz layout"),
            ],
            "auto",
        ),
        display(
            A2600_PHOSPHOR_KEY,
            "Phosphor persistence",
            "Blend the previous picture into the next one, as a television does.",
            &[
                ("off", "Off"),
                ("low", "Low"),
                ("medium", "Medium"),
                ("high", "High"),
            ],
            "off",
        ),
        display(
            A2600_ASPECT_KEY,
            "Aspect ratio",
            "Television 4:3, or the picture's own square pixels.",
            &[("tv", "4:3"), ("square", "Square pixels")],
            "tv",
        ),
    ];
    if host {
        let jacks: Vec<(&str, &str)> = DEVICES
            .iter()
            .map(|&(_, key, label)| (key, label))
            .collect();
        categories.push(OptionCategory {
            key: "controls".into(),
            label: "Controls".into(),
            description: "What is plugged into each jack.".into(),
        });
        for (port, key) in A2600_PORT_KEYS.into_iter().enumerate() {
            let mut row = def(
                "controls",
                key,
                if port == 0 { "Left jack" } else { "Right jack" },
                "Choose what is plugged into this jack. The change applies at once.",
                &jacks,
                "joystick",
            );
            row.enhancement = Some(EnhancementClass::Configuration);
            defs.push(row);
        }
    }
    if host {
        categories.push(OptionCategory {
            key: "general".into(),
            label: "General".into(),
            description: "Atari 2600: how the console runs and how it powers on. A power-on choice applies the next time the game starts."
                .into(),
        });
        let mut run_ahead = def(
            "general",
            A2600_RUN_AHEAD_KEY,
            "Run-ahead",
            "Show the picture a field or two ahead of the controls, to hide input delay. It costs the same processing time again for each field. Refused under Hardcore, Ranked and Verify.",
            &[("0", "Off"), ("1", "1 field"), ("2", "2 fields")],
            "0",
        );
        run_ahead.enhancement = Some(EnhancementClass::InformedPresentation);
        defs.push(run_ahead);
    }
    if host {
        let launch_row =
            |key: &str, label: &str, description: &str, list: &[(&str, &str)], default: &str| {
                let mut row = def("general", key, label, description, list, default);
                row.takes_effect_on_load = true;
                row.enhancement = Some(EnhancementClass::Configuration);
                row
            };
        defs.push(launch_row(
            crate::a7800::HARDWARE_KEY,
            "Hardware",
            "Choose the console this Atari 2600 cartridge runs on.",
            &[("2600", "2600"), ("7800", "7800")],
            "2600",
        ));
        let mut standard = launch_row(
            A2600_STANDARD_KEY,
            "TV standard",
            "Auto uses the standard the catalogue records for the game, and NTSC for a game it does not know. Forcing another standard changes the machine and is refused under Hardcore, Ranked and Verify.",
            &[
                ("auto", "Auto"),
                ("ntsc", "NTSC"),
                ("pal", "PAL"),
                ("secam", "SECAM"),
            ],
            "auto",
        );
        standard.enhancement = Some(EnhancementClass::MachineAltering);
        defs.push(standard);
        defs.push(launch_row(
            "a2600_tv_type",
            "TV type switch",
            "The TV type switch (Color or B&W) at power-on. SECAM consoles ignore it.",
            &[("colour", "Color"), ("bw", "B&W")],
            "colour",
        ));
        defs.push(launch_row(
            "a2600_difficulty_left",
            "Left difficulty",
            "The left difficulty switch at power-on. B (Amateur) is how a console ships.",
            &[("a", "A (Pro)"), ("b", "B (Amateur)")],
            "b",
        ));
        defs.push(launch_row(
            "a2600_difficulty_right",
            "Right difficulty",
            "The right difficulty switch at power-on. B (Amateur) is how a console ships.",
            &[("a", "A (Pro)"), ("b", "B (Amateur)")],
            "b",
        ));
        let mut power_on = launch_row(
            A2600_POWER_ON_KEY,
            "Power-on cartridge state",
            "Documented starts every cartridge on the bank its hardware selects. Randomised picks the bank from the session seed, as a real cartridge may power up, and is refused under Hardcore, Ranked and Verify.",
            &[("documented", "Documented"), ("seeded", "Randomised")],
            "documented",
        );
        power_on.enhancement = Some(EnhancementClass::MachineAltering);
        defs.push(power_on);
        let mut fast_load = launch_row(
            A2600_FAST_LOAD_KEY,
            "Supercharger fast load",
            "Off loads a Supercharger tape with the BIOS loader, as the console does. On skips the loader and the tape and starts the game at once, on an NTSC console. It changes the machine and is refused under Hardcore, Ranked and Verify.",
            &[("off", "Off"), ("on", "On")],
            "off",
        );
        fast_load.enhancement = Some(EnhancementClass::MachineAltering);
        defs.push(fast_load);
        let mut elf_fast = launch_row(
            A2600_ELF_FAST_KEY,
            "ELF fast Arm",
            "Off runs an ELF cartridge at the 168 MHz clock of the hardware, with the Cortex-M4 cycle costs. On runs each Arm instruction in one cycle at 300 MHz. It changes the machine and is refused under Hardcore, Ranked and Verify.",
            &[("off", "Off"), ("on", "On")],
            "off",
        );
        elf_fast.enhancement = Some(EnhancementClass::MachineAltering);
        defs.push(elf_fast);
    }
    (categories, defs)
}

impl A2600Session {
    /// An event from the player or from a movie, once its source is admitted.
    fn accept_event(&mut self, ev: &HostEvent) -> Result<(), EventError> {
        if let HostEventKind::Option { key, value } = &ev.kind {
            return self.live_option(key, value);
        }
        let at = ev.at.unwrap_or_else(|| self.cut());
        let stamped = HostEvent {
            at: Some(at),
            kind: self.older_event(ev.at, &ev.kind)?,
        };
        submit_a2600_input(&mut self.system, &stamped)?;
        self.note_paddles(&stamped.kind);
        if let HostEventKind::AtariAttach { port, device } = stamped.kind
            && stamped.at == Some(self.system.cut())
            && let Some(controller) = Controller::from_code(device)
            && let Ok(port) = usize::try_from(port)
        {
            let mut controllers = self.controllers();
            if controller == Controller::CompuMate {
                controllers = [controller; 2];
            } else if let Some(jack) = controllers.get_mut(port) {
                *jack = controller;
            }
            self.pending_attach = Some((self.system.cut().edge, controllers));
        }
        if matches!(stamped.kind, HostEventKind::Reset(ResetKind::PowerOn)) {
            self.debug.rebooted(self.system.cut());
        }
        // Every accepted input leaves the cold-boot timeline.
        self.cold_boot_invalidated = true;
        Ok(())
    }

    /// Plug a device in at the current cut, for the player or for a movie.
    fn plug(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.devices(port).is_empty() {
            return Err(ControlError::Unsupported);
        }
        if !self.devices(port).iter().any(|d| d.id == device) {
            return Err(ControlError::Unsupported);
        }
        if self.device(port) == Some(device) {
            return Ok(());
        }
        let code = u8::try_from(device).map_err(|_| ControlError::Invalid)?;
        self.accept_event(&HostEvent {
            at: None,
            kind: HostEventKind::AtariAttach { port, device: code },
        })
        .map_err(|error| match error {
            EventError::Unsupported => ControlError::Invalid,
            _ => ControlError::Refused,
        })?;
        Ok(())
    }
}

impl VerifyGate for A2600Session {
    fn enter_verify(&mut self) -> Result<VerifyHold, DebugError> {
        check_vacant(self.active_integrity_claim())?;
        self.enter_integrity_claim(IntegrityClaim::Verify)?;
        Ok(VerifyHold::mint())
    }

    fn feed_verified(&mut self, _: &VerifyHold, event: HostEvent) -> Result<(), EventError> {
        check_fed(self.active_integrity_claim())?;
        match event.kind {
            HostEventKind::PortDevice { port, device } => {
                self.plug(port, device).map_err(port_error)
            }
            _ => self.accept_event(&event),
        }
    }

    fn leave_verify(&mut self, _: VerifyHold) {
        self.leave_integrity_claim();
    }

    fn holds_verify(&self) -> bool {
        self.active_integrity_claim() == Some(IntegrityClaim::Verify)
    }
}

impl CoreSession for A2600Session {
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
        let window = self.window();
        AvInfo {
            width: present::WIDTH_PX,
            height: u32::from(window.height),
            max_width: present::WIDTH_PX,
            max_height: present::MAX_HEIGHT_PX,
            aspect: self.aspect(u32::from(window.height)),
            fps: self.fps(),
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
        (self.settings.config.scheme == Scheme::Ar).then_some(self as &mut dyn MediaControl)
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.debug.faults.take()
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        check_live_event(self.active_integrity_claim(), &ev.kind, &A2600_PORT_KEYS)?;
        self.accept_event(&ev)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let retained = ctl.phase == ExecutionPhase::Retained;
        // A stopped field has no canonical image to keep.
        if retained && self.partial.is_none() {
            self.open_rewind();
        }
        let result = if retained && self.debug_active() {
            self.advance_debug(ctl, out.audio)
        } else if self.debug.take_pause() {
            let cut = self.cut();
            RunOutcome::Stopped(stopped(cut, cut))
        } else {
            let result = self.advance_field(ctl, out.audio);
            if result == RunOutcome::FrameDone && self.debug.take_field_pause() {
                let cut = self.cut();
                let mut reason = stopped(cut, cut);
                reason.field_finalized = true;
                RunOutcome::Stopped(reason)
            } else {
                result
            }
        };
        let finished = match &result {
            RunOutcome::FrameDone => true,
            RunOutcome::Stopped(reason) => reason.field_finalized,
        };
        let done = finished && retained;
        if done && let Some(notice) = self.take_eeprom_notice() {
            out.effects.stage(notice);
        }
        let predicted = ctl.video
            && result == RunOutcome::FrameDone
            && retained
            && self.claim.is_none()
            && !self.debug_active()
            && !self.debug.edit.has_freezes()
            && self.run_ahead.is_some_and(|depth| self.predict(depth));
        let this: &'frame Self = self;
        out.video = if !ctl.video || !finished {
            VideoOut::None
        } else {
            let shown = match (&this.prediction, predicted) {
                (Some(prediction), true) => &prediction.shown,
                _ => &this.shown,
            };
            this.frame(shown).map_or(VideoOut::None, VideoOut::Software)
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
        let config = self.settings.config;
        let [left, right] = self.system.a2600_controllers();
        let mut enhancements = Vec::new();
        // Machine-altering (ADR-0020, "Options and claims"): a standard forced
        // away from the catalogue's, cheats and patched ROM, randomised power-on
        // banks (matching the schema row that names them), the Supercharger fast
        // load (#1098) and the ELF fast Arm (#1187). A non-stock TIA revision is
        // a Configuration, not an
        // alteration: the report records it under `a2600_revision`, and only the
        // claim gate (`enter_integrity_claim`) holds a stock console.
        if self.settings.forced_standard
            || self.cheats_active
            || config.boot_banks == BootBanks::Seeded
            || config.fast_tape_load
            || config.elf_fast
        {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        if self.render.is_some() {
            enhancements.push(EnhancementClass::InformedPresentation);
        }
        IntegrityReport {
            options: vec![
                ("a2600_standard".into(), format!("{:?}", config.standard)),
                ("a2600_revision".into(), format!("{:?}", config.revision)),
                ("a2600_scheme".into(), format!("{:?}", config.scheme)),
                (
                    "a2600_boot_banks".into(),
                    format!("{:?}", config.boot_banks),
                ),
                (
                    A2600_FAST_LOAD_KEY.into(),
                    if config.fast_tape_load { "on" } else { "off" }.into(),
                ),
                (
                    A2600_ELF_FAST_KEY.into(),
                    if config.elf_fast { "on" } else { "off" }.into(),
                ),
                ("a2600_seed".into(), format!("{:016x}", config.seed)),
                (
                    "a2600_ports".into(),
                    format!("{}/{}", left.code(), right.code()),
                ),
            ],
            hacks: Vec::new(),
            enhancements,
        }
    }
}

impl OptionSet for A2600Session {
    fn categories(&self) -> &[OptionCategory] {
        &self.option_categories
    }

    fn schema(&self) -> &[OptionDef] {
        &self.option_defs
    }

    fn value(&self, key: &str) -> Option<&str> {
        Some(match key {
            A2600_PALETTE_KEY => match self.settings.palette {
                // No choice stores PAL-M: it has no palette here.
                None | Some(VideoStandard::PalM) => "auto",
                Some(VideoStandard::Ntsc) => "ntsc",
                Some(VideoStandard::Pal) => "pal",
                Some(VideoStandard::Secam) => "secam",
            },
            A2600_WINDOW_KEY => match self.settings.crop {
                Crop::Auto => "auto",
                Crop::Layout(Layout::Hz60) => "layout-60",
                Crop::Layout(Layout::Hz50) => "layout-50",
                Crop::User(_) => "custom",
            },
            A2600_PHOSPHOR_KEY => match self.settings.phosphor {
                Persistence::Off => "off",
                Persistence::Low => "low",
                Persistence::Medium => "medium",
                Persistence::High => "high",
            },
            A2600_ASPECT_KEY => match self.settings.aspect {
                Aspect::Tv => "tv",
                Aspect::Square => "square",
            },
            key if A2600_PORT_KEYS.contains(&key) => {
                let port = A2600_PORT_KEYS.iter().position(|&k| k == key)?;
                let controller = self.controllers()[port];
                return a2600_controller_value(controller);
            }
            A2600_RUN_AHEAD_KEY => match self.run_ahead.map(NonZeroU8::get) {
                None => "0",
                Some(1) => "1",
                Some(_) => "2",
            },
            _ => return None,
        })
    }
}

/// The cassette deck of a Supercharger. There is no disc to eject: the image
/// index is the load the tape is cued to.
impl MediaControl for A2600Session {
    fn ejected(&self) -> bool {
        false
    }

    fn image_count(&self) -> u32 {
        self.tape().map_or(0, |tape| tape.loads)
    }

    fn image_index(&self) -> u32 {
        self.tape().map_or(0, |tape| tape.selected)
    }

    fn set_ejected(&mut self, _ejected: bool) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        self.tape_key(TapeKey::Cue(index))
    }

    fn tape(&self) -> Option<TapeStatus> {
        let status = self.system.a2600_tape_status()?;
        let count = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
        Some(TapeStatus {
            loads: count(status.loads),
            selected: count(status.selected),
            playing: status.playing,
            position: status.position,
            length: status.length,
            rate: status.rate,
            cues: status.cues,
            requested_id: status.requested_id,
        })
    }

    fn tape_key(&mut self, key: TapeKey) -> Result<(), ControlError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::AtariTape(key),
        })
        .map_err(|_| ControlError::Refused)
    }
}

impl PortSet for A2600Session {
    fn devices(&self, port: u32) -> &[PortDevice] {
        usize::try_from(port)
            .ok()
            .and_then(|port| self.devices.get(port))
            .map_or(&[], Vec::as_slice)
    }

    fn device(&self, port: u32) -> Option<u32> {
        let controllers = self.controllers();
        let port = usize::try_from(port).ok()?;
        controllers.get(port).map(|c| u32::from(c.code()))
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        self.paddle_jack(path).map(|_| &A2600_PADDLE_PAIR)
    }

    fn binding_hints(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        self.paddle_hints(path)
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.paddle_state(path)
    }

    /// Plug a device in at the current cut. The attach is a timestamped,
    /// recorded input: the machine is never rebuilt.
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        check_live_port(self.claim)?;
        self.plug(port, device)
    }
}

impl MemoryMap for A2600Session {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const EEPROM: MemoryDescriptor = MemoryDescriptor {
            space: EEPROM_SPACE,
            start: 0,
            len: EEPROM_LEN as u64,
            read_only: true,
            big_endian: false,
        };
        if self.saves.is_some() {
            core::slice::from_ref(&EEPROM)
        } else {
            &[]
        }
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then(|| self.confirmed_eeprom()).flatten()
    }
}

impl A2600Session {
    pub(crate) fn positional_len(&self) -> usize {
        self.system.a2600_positional_len()
    }

    /// The File bound of this configuration.
    ///
    /// # Errors
    /// Refuses a configuration whose File size cannot be represented.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.file_tools()?.size_bound();
        Ok(bound.max(self.positional_len()))
    }

    fn file_tools(&mut self) -> Result<&mut A2600FileTools, StateError> {
        if self.states.file.is_none() {
            self.states.file = Some(self.system.a2600_file_tools().map_err(file_error)?);
        }
        Ok(self
            .states
            .file
            .as_mut()
            .expect("File tools were just built"))
    }

    /// # Errors
    /// Refuses a provisional or incompatible state.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let states = &mut *self.states;
        let hash = states.hash.get_or_insert_with(|| {
            let (scratch, hash) = self.system.hash_tools();
            states.scratch = scratch;
            hash
        });
        self.system
            .state_hash(&mut states.scratch, hash)
            .map_err(positional_error)
    }

    fn save_bytes(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        match ctx {
            StateContext::File => {
                let bound = self.file_tools()?.size_bound();
                let mut bytes = core::mem::take(&mut self.states.bytes);
                bytes.resize(bound, 0);
                let used = {
                    let tools = self.states.file.as_mut().expect("File tools exist");
                    self.system.a2600_save_file(&mut bytes, tools)
                };
                let result = used
                    .map_err(file_error)
                    .and_then(|used| sink.write(&bytes[..used]));
                self.states.bytes = bytes;
                result
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let len = self.positional_len();
                let mut bytes = core::mem::take(&mut self.states.bytes);
                bytes.resize(len, 0);
                let result = self
                    .system
                    .a2600_encode(&mut bytes, &mut self.states.scratch)
                    .map_err(positional_error)
                    .and_then(|()| sink.write(&bytes));
                self.states.bytes = bytes;
                result
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    fn load_bytes(&mut self, ctx: StateContext, input: &[u8]) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        match ctx {
            StateContext::File => {
                self.file_tools()?;
                let tools = self.states.file.as_mut().expect("File tools exist");
                self.system
                    .a2600_load_file(input, tools)
                    .map_err(file_error)?;
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .a2600_decode(input, &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.cold_boot_invalidated = true;
        self.clear_rewind();
        self.restored_timeline();
        Ok(())
    }
}

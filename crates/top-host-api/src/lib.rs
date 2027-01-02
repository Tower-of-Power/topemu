// SPDX-License-Identifier: MPL-2.0
//! Host-facing session contract (ADR-0006 §1.2).
#![no_std]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

use alloc::{boxed::Box, string::String, vec::Vec};

pub mod achievements;
pub mod aux_screen;
mod av;
pub mod clock;
pub mod controls;
mod debug;
mod entries;
mod execution;
pub mod gb;
pub mod guest;
pub mod keyboard;
pub mod keys;
pub mod neogeo;
pub mod observe;
#[path = "debug/pcfx_timing.rs"]
pub mod pcfx_timing;
pub mod posted;
pub mod saves;
pub mod status;
pub mod wire;
pub mod wswan;

pub use achievements::{AchievementConsole, AchievementMemory};
pub use aux_screen::{
    AuxAudioSink, AuxCorner, AuxDeclarationError, AuxPicture, AuxPlacement, AuxSide,
    AuxSurfaceInfo, AuxTap, AuxView,
};
pub use av::*;
pub use controls::{DeviceControls, DeviceInput};
pub use debug::*;
pub use entries::{
    IntegrityClaim, cheat_entry, entry_binds, entry_list, entry_list_with, patch_entry,
    refused_class,
};
pub use execution::{
    ExecutionAlternative, ExecutionData, ExecutionIdentity, ExecutionProfile, ExecutionReport,
};
pub use keys::{DeviceKeys, KeySet};
pub use saves::{SaveDecl, SaveId};
pub use status::{IconRow, MachineStatus, PanelIcons, ScreenOrientation, ScreenRotation};
pub use top_bus::{
    DevicePath,
    av::{Level, RumbleMotor},
};
pub use top_time::{DomainId, Time};
pub mod a5200;
pub mod a8;

/// Registered SVP clock enhancement, shared by session and host settings.
pub const SVP_CLOCK_KEY: &str = "HACK-0021";
/// Clock multiplier of the Mega Drive's 68000, in percent.
pub const MD_M68K_CLOCK_KEY: &str = "md_m68k_clock";
pub const X32_FAST_CARTRIDGE_ROM_KEY: &str = "HACK-0027";
/// Construction-time execution profile for the Jaguar.
pub const JAG_EXECUTION_PROFILE_KEY: &str = "jag_execution_profile";

pub const ENHANCED_PSG_KEY: &str = "sms_enhanced_psg";
pub const ENHANCED_PSG_LABEL: &str = "Enhanced PSG (Enhancement)";
pub const ENHANCED_PSG_HELP: &str = "Give two tone channels synth voices and a short echo. This sound is not hardware-accurate. Applies at the next game start.";
pub const ENHANCED_PSG_COLD_BOOT: &str = "Switch Enhanced PSG off and restart the game.";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EnhancedPsgOverride {
    #[default]
    Game,
    On,
    Off,
}

impl EnhancedPsgOverride {
    pub const OPTIONS: [(Self, &'static str, &'static str); 3] = [
        (Self::Game, "game", "Use game setting"),
        (Self::On, "on", "On for all games"),
        (Self::Off, "off", "Off for all games"),
    ];

    #[must_use]
    pub fn from_key(key: Option<&str>) -> Self {
        Self::OPTIONS
            .iter()
            .find_map(|&(choice, id, _)| (Some(id) == key).then_some(choice))
            .unwrap_or_default()
    }

    #[must_use]
    pub const fn resolve(self, game: bool) -> bool {
        match self {
            Self::Game => game,
            Self::On => true,
            Self::Off => false,
        }
    }
}

pub trait CoreSession {
    fn info(&self) -> &CoreInfo;
    fn caps(&self) -> &SessionCaps;
    fn av_info(&self) -> AvInfo;
    /// Main-screen turn and panel lights at the current cut (ADR-0089).
    /// Read after each retained frame step, even a repeat, and again after
    /// reset, restore or a live override. Reads never advance or acknowledge
    /// anything. `None` leaves the host's existing presentation path in use.
    fn machine_status(&self) -> Option<MachineStatus> {
        None
    }
    /// The handheld's panel at this cut, separate from the native scan
    /// (ADR-0051 §§6, 8). Read again after a restore or a live option.
    fn wswan_panel(&self) -> Option<wswan::Panel> {
        None
    }
    fn options(&mut self) -> &mut dyn OptionSet;
    fn ports(&mut self) -> &mut dyn PortSet;
    fn media(&mut self) -> Option<&mut dyn MediaControl>;
    fn memory(&self) -> &dyn MemoryMap;
    /// Level effects at the current cut, each one the session has, in a
    /// stable order (ADR-0006 §1.7). They are a function of machine state
    /// (ADR-0003 §10). The host reads them after every run it keeps and
    /// after every load, and asserts them on its devices.
    /// Returns None when the composition cannot report levels.
    fn levels(&self) -> Option<&[Level]>;
    /// # Errors
    /// Returns an error if the event is refused. A refused event changes
    /// nothing and is never dropped in silence (ADR-0003 §10).
    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError>;
    /// Runs to the next frame cut, or to an earlier stop. This is the only
    /// call that advances emulated time: a run that stopped is resumed by
    /// the next call (ADR-0005 §2.1, rule 3).
    ///
    /// The session assigns `out.video` on every call and never reads what
    /// the caller left there. A software frame borrows session storage
    /// until the next call into the session (ADR-0005 §5.1), so the
    /// session stays borrowed for `'frame`. The sinks belong to the host.
    /// They have their own lifetime, and each batch is theirs only for
    /// the duration of the callback.
    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome;
    /// # Errors
    /// Returns an error if the requested context or destination is unavailable.
    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError>;
    /// # Errors
    /// Returns an error for an invalid, incompatible or unsupported state.
    /// If `caps().preserves_state_on_load_failure` is true, a refused load
    /// leaves the live state intact. Otherwise the session driver must save
    /// the live state before attempting the load and restore it on refusal
    /// (frontend plan §8.1, Q19).
    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError>;
    fn release_state(&mut self, token: StateToken);
    /// The same as pushing `HostEventKind::Reset` with no timestamp,
    /// including its answer: a session that cannot perform `kind` returns
    /// `Unsupported` and changes nothing.
    ///
    /// # Errors
    /// Returns the refusal `push_event` would return for the same event.
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError>;
    /// The choice and frozen schedule actually running (ADR-0076). A foreign
    /// or unconverted core supplies no evidence and cannot support a claim.
    fn execution(&self) -> Option<ExecutionReport> {
        None
    }
    /// The running board requires a cold Exact restart for movies (including
    /// unchecked playback), private netplay and debugger attachment (ADR-0076
    /// §4). Other boards can still admit matching schedules under their rules.
    fn local_play_only(&self) -> bool {
        false
    }
    /// The next qualified choice, with the schedule it would actually use.
    fn lighter_execution(&self) -> Option<ExecutionAlternative> {
        None
    }
    /// At a cut, enable only Proved paths sharing the entire live identity.
    /// This host control must never become an input or change guest state.
    ///
    /// # Errors
    /// Refuse without mutation if locked or if the selection would change
    /// identity. Success must publish the promised report immediately.
    fn switch_proved(&mut self, _choice: ExecutionProfile) -> Result<(), EventError> {
        Err(EventError::Unsupported)
    }
    fn integrity(&self) -> IntegrityReport;
    /// Guest diagnostics found since the last call (`guest`). They describe
    /// the running program, never change emulation, and each kind is
    /// reported at most once per session. The host takes them after runs.
    fn take_guest_diagnostics(&mut self) -> Vec<guest::GuestDiagnostic> {
        Vec::new()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe>;
    fn layers(&mut self) -> Option<&mut dyn LayerTap>;
    /// Docked parts that own their own auxiliary screen and/or speaker
    /// (ADR-0078). Sessions without such parts return `None`.
    fn aux(&mut self) -> Option<&mut dyn AuxTap> {
        None
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreInfo {
    pub name: String,
    pub version: String,
    pub build_id: String,
    pub systems: Vec<String>,
    pub content_types: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent capabilities.
pub struct SessionCaps {
    pub probe: bool,
    pub layers: bool,
    pub timestamped_input: bool,
    pub managed_states: bool,
    pub determinism_claim: bool,
    /// A refused `CoreSession::load_state` leaves the live state intact.
    pub preserves_state_on_load_failure: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunControl {
    /// Delivery requests only. Native synthesis proceeds with or without them.
    pub video: bool,
    pub audio: bool,
    pub audio_never_needed: bool,
    pub phase: ExecutionPhase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionPhase {
    Retained,
    Replay,
    Speculative,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RunOutcome {
    FrameDone,
    Stopped(StopReason),
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateContext {
    File = 0,
    SameInstance = 1,
    SameBinary = 2,
    Netplay = 3,
    SameInstanceManaged = 4,
}

/// Only managed states need release. Ordinary states live in the host buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateToken {
    Unmanaged,
    Managed([u8; 16]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateSource<'a> {
    Bytes(&'a [u8]),
    Managed([u8; 16]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateError {
    /// A user load was denied by the integrity gate.
    Refused,
    Unsupported,
    Invalid,
    Incompatible,
    IncompatibleOption(&'static str),
    BufferTooSmall,
    /// Another unit is in this socket than when the state was saved, or the
    /// socket was empty then (ADR-0070 T3). `unit` is the tag of the one that
    /// has to go in, `None` if the present one has to come out.
    OtherUnit {
        at: DevicePath,
        unit: Option<[u8; 32]>,
    },
}

pub trait StateSink {
    /// May be called more than once for one image. The bytes are in order.
    ///
    /// # Errors
    /// Returns an error if the destination cannot hold the image.
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResetKind {
    Soft,
    PowerOn,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostEvent {
    /// If omitted, the session stamps the event at the frame cut.
    pub at: Option<Time>,
    pub kind: HostEventKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventError {
    /// The timestamp is before the current cut.
    Past,
    /// The queue has no place left.
    Full,
    Unsupported,
    /// The integrity gate refused it, or the machine takes no such event at this
    /// moment.
    Refused,
}

/// The older name of [`PointerInput`].
pub type GunInput = PointerInput;

/// One complete sample of a pointer. An offscreen gun cannot stimulate the beam.
///
/// A contact pointer (a touch panel and its stylus) uses the same sample, with
/// the coordinates in the panel's own pixels. Button bit 0 is the contact, and
/// a lifted pointer is offscreen with no button.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PointerInput {
    pub x: u16,
    pub y: u16,
    pub offscreen: bool,
    pub buttons: u8,
}
impl Default for PointerInput {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            offscreen: true,
            buttons: 0,
        }
    }
}

/// Geometry of an active beam inside a resolved software picture. All source
/// rectangles use the picture's pixel grid, before host scaling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GunGeometry {
    pub source: [u32; 2],
    /// x, y, width, height within the source picture.
    pub active: [u32; 4],
    pub beam: [u16; 2],
}

/// A light gun whose samples count their lines from the first raster of the
/// field, not from the top of the picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RasterGun {
    /// The raster where the picture starts.
    pub first: u16,
    pub picture: GunGeometry,
}

impl RasterGun {
    /// The column and the raster of a pixel of the source picture. `None` on
    /// its border and outside it.
    #[must_use]
    pub fn aim(&self, pixel: [u32; 2]) -> Option<[u16; 2]> {
        let [left, top, width, height] = self.picture.active;
        let scale = |place: u32, start: u32, size: u32, beam: u16| {
            let inside = place.checked_sub(start).filter(|&inside| inside < size)?;
            u16::try_from(u64::from(inside) * u64::from(beam) / u64::from(size)).ok()
        };
        let [columns, lines] = self.picture.beam;
        let line = scale(pixel[1], top, height, lines)?;
        Some([
            scale(pixel[0], left, width, columns)?,
            self.first.checked_add(line)?,
        ])
    }
}

/// Relative motion and held buttons, with button 1 in bit 0.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TrackballInput {
    pub delta: [i16; 2],
    pub buttons: u8,
}

/// Default host pad for a multitap socket. Team Players reserve the first
/// two logical pads for the two physical ports. EA uses both ports together.
#[must_use]
pub const fn multitap_pad(port: u8, socket: u8, ea: bool) -> u8 {
    if ea {
        socket
    } else if socket == 0 {
        port
    } else {
        1 + port * 3 + socket
    }
}

/// Width of a Game Boy Pocket Camera sensor frame in pixels (ADR-0025 §7.1).
pub const GB_CAMERA_WIDTH: usize = 128;
/// Height of a Game Boy Pocket Camera sensor frame in pixels (ADR-0025 §7.1).
pub const GB_CAMERA_HEIGHT: usize = 112;
/// Pixel count of one normalized `128 × 112` L8 Game Boy Pocket Camera frame.
pub const GB_CAMERA_PIXELS: usize = GB_CAMERA_WIDTH * GB_CAMERA_HEIGHT;

/// Atari Lynx button masks for [`HostEventKind::Pad`].
pub mod lynx_buttons {
    /// Option 1 (joypad L).
    pub const OPTION_1: u16 = 1 << 10;
    /// Option 2 (joypad R).
    pub const OPTION_2: u16 = 1 << 11;
    /// Pause (joypad Start).
    pub const PAUSE: u16 = 1 << 3;
}

/// Host events are the only way in for outside input (ADR-0003 §10).
/// `CoreSession::reset` and the `MediaControl` setters push the same
/// events, stamped at the current cut. Movies and netplay need stable, explicit
/// event tags independent of variant order: a new variant also takes a new
/// tag in [`wire`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostEventKind {
    /// The whole state of one pad. Bit `n` of `buttons` is libretro's
    /// `RETRO_DEVICE_ID_JOYPAD` id `n`, as in its joypad bitmask. The
    /// session maps those ids to the machine's buttons.
    Pad {
        port: u32,
        buttons: u16,
    },
    /// The whole state of one device that declares its controls
    /// ([`PortSet::controls`], ADR-0065 §3). A device that takes this event
    /// refuses `Pad`. The session checks it with [`controls::admit_device`]
    /// before anything changes.
    Device {
        path: DevicePath,
        input: DeviceInput,
    },
    /// Every key that is down on one device that declares its keys
    /// ([`PortSet::keys`], ADR-0067 §2). The same set twice changes nothing.
    /// The session checks it with [`keys::admit_keys`] before anything
    /// changes.
    Keys {
        path: DevicePath,
        down: KeySet,
    },
    /// The device at this path changes while the machine runs (ADR-0065 §7).
    /// `device` is the id of its declaration in the port, 0 for nothing. With 0
    /// it takes anything out, a card too. With another id it plugs in only what
    /// holds no data: a medium with bytes of its own goes in with
    /// [`Self::Insert`].
    Attach {
        path: DevicePath,
        device: u32,
    },
    /// A medium with bytes of its own goes in while the machine runs: a card or
    /// a floppy (ADR-0070 §2.4). The bytes are not here. The host gives them to
    /// the session first. An event that names an image the session was not given
    /// is refused with [`EventError::Refused`], and nothing changes.
    Insert {
        path: DevicePath,
        /// The id of its declaration in the port.
        device: u32,
        /// Which medium it is: the tag of a unit, or the digest of a base.
        medium: [u8; 32],
        /// SHA-256 of the image that it holds now, all parts.
        image: [u8; 32],
        /// The player's write-protect switch: the machine cannot write to it.
        protected: bool,
        /// Seconds that its clock part was away; 0 without one. The host works
        /// them out (ADR-0069) and a replay takes these.
        away: u64,
    },
    /// The player changes a clock while the machine runs (ADR-0069 §4). `path`
    /// is [`DevicePath::CONSOLE`] for the clocks of the console and its
    /// cartridge, and the path of the device for one in a memory unit. It takes
    /// effect at the present cut. A session without a clock there answers
    /// [`EventError::Unsupported`].
    Clock {
        path: DevicePath,
        act: clock::ClockAct,
    },
    /// An encoded device-to-host PS/2 scan byte.
    Ps2Byte {
        port: u32,
        byte: u8,
    },
    /// Mega Anser Ten Key Pad matrix in wire byte order.
    TenKey {
        port: u32,
        rows: [u8; 10],
    },
    /// Beams broken on the Activator ring, as [`keyboard::ACTIVATOR`] bits.
    Activator {
        port: u32,
        sensors: u16,
    },
    /// One pad plugged into a multitap socket (0..4).
    TapPad {
        /// True for the two-plug EA adapter.
        ea: bool,
        port: u32,
        socket: u8,
        buttons: u16,
    },
    /// Absolute active-beam coordinates. Button bits are the attached gun's
    /// wire order (Menacer Start/C/A/B, Justifier Start/trigger).
    ///
    /// Also carries a contact pointer (a touch panel), in the device's own
    /// pixels: see [`PointerInput`].
    Gun {
        port: u32,
        secondary: bool,
        input: GunInput,
    },
    /// Relative mouse motion: +X right, +Y up. Buttons: left/right/middle/Start.
    Mouse {
        port: u32,
        dx: i32,
        dy: i32,
        buttons: u8,
    },
    /// Saturn adapter key position (crates/top-io/src/lib.rs), with one make or break per event.
    SaturnKey {
        port: u32,
        code: u8,
        down: bool,
    },
    /// Complete XBAND Set 2 make or break sequence, padded with zero bytes.
    XbandKey {
        port: u32,
        scan: [u8; 8],
    },
    /// The port holds this device from the current cut on. `device` is an id
    /// of [`PortSet::devices`]. The host hands it to [`PortSet::set_device`];
    /// a session's own queue does not take it.
    PortDevice {
        port: u32,
        device: u32,
    },
    /// The whole set of enabled cheats from the current cut on, each code in
    /// the notation of the active-entry list (ADR-0042 §2.4). An empty list
    /// removes every cheat. The host applies it; a session's own queue does
    /// not take it.
    Cheats {
        codes: Vec<String>,
    },
    /// LED levels: Caps Lock / Num Lock / Scroll Lock in bits 2 / 1 / 0.
    SaturnLeds {
        port: u32,
        locks: u8,
    },
    /// Absolute paddle knob position and fire button.
    Paddle {
        port: u32,
        position: u8,
        fire: bool,
    },
    Trackball {
        port: u32,
        input: TrackballInput,
    },
    /// SC-3000 levels at the current cut. The seven matrix rows use bits
    /// 0–7 for port A and 8–11 for port B. RESET drives a separate input.
    ScKeyboard {
        rows: [u16; 7],
        reset: bool,
    },
    /// Momentary Game Reset/Select and latched TV type/difficulty levels.
    /// True means pressed for `reset` and `select`, Colour for `color`
    /// (SWCHB D3 = 1), and position A for each `difficulty_a` entry (left, right).
    /// Power uses `Reset(PowerOn)`.
    AtariSwitches {
        reset: bool,
        select: bool,
        color: bool,
        difficulty_a: [bool; 2],
    },
    /// Both paddles in jack order A, B. The resistance step spans 0 Ω to 1 MΩ.
    AtariPaddles {
        port: u32,
        resistance: [u16; 2],
        fire: [bool; 2],
    },
    /// Signed relative wheel steps and the current fire level. Positive steps
    /// advance the Gray sequence 11 → 01 → 00 → 10 → 11.
    AtariDriving {
        port: u32,
        steps: i16,
        fire: bool,
    },
    /// Four keypad rows in order. Column 1 is bit 0 (pin 5), column 2 is
    /// bit 1 (pin 9), and column 3 is bit 2 (pin 6), per R-IO §5.
    /// The Jaguar pad's twelve keys use the same layout for ports 0 and 1:
    /// rows `1 2 3`, `4 5 6`, `7 8 9`, `* 0 #`, left column in bit 0.
    AtariKeypad {
        port: u32,
        rows: [u8; 4],
    },
    /// Joystick directions (up, down, left, right in bits 0 through 3)
    /// and three independent trigger levels. Extra buttons are ordered by jack
    /// pins 5, 9. True means pressed. The core applies the attached device's
    /// polarity: INPT reads 1 for a pressed Booster Grip button and 0 for
    /// a pressed Mega Drive C or `Joy2B+` button (R-IO §6 item 31, §7 items 32/36).
    AtariJoypadExtra {
        port: u32,
        directions: u8,
        fire: bool,
        extra: [bool; 2],
    },
    /// One key transition on the keyboard that occupies both jacks.
    /// Column 0–9 and row 0–3 use the R-IO matrix order. Admitted only while
    /// the `CompuMate` is plugged in.
    AtariCompuMateKey {
        column: u8,
        row: u8,
        down: bool,
    },
    /// State of both modifier keys on the two-jack keyboard.
    AtariCompuMateModifiers {
        function: bool,
        shift: bool,
    },
    /// Plug `device` into `port` (0 left, 1 right) at the event tick, with no
    /// restart. `device` is the stable code of the Atari 2600 controller
    /// (0 open, 1 joystick, 2 paddles, 3 driving, 4 keypad, 5 Booster Grip,
    /// 6 Mega Drive pad, 7 `Joy2B+`, 8 `SaveKey`, 9 `AtariVox`, 10 Trak-Ball,
    /// 11 Atari mouse, 12 Amiga mouse, 13 `CompuMate`, 14 `MindLink`,
    /// 15 XG-1 light gun). The new device starts released; the host then sends
    /// its samples. The `CompuMate` keyboard fills both jacks whichever `port` names it, and replacing it
    /// frees both. Movies and netplay record the attach like any other input.
    /// The Atari 7800 has its own codes (0 open, 1 `ProLine`, 2 light gun,
    /// 3 paddles, 4 Trak-Ball, 5 joystick, 6 driving, 7 keypad, 8 ST mouse,
    /// 9 Amiga mouse, 10 `SaveKey`/`AtariVox`, 11 SNES2Atari).
    AtariAttach {
        port: u32,
        device: u8,
    },
    /// Arcade Neo Geo mahjong panel key matrix (S-NG-MVS quirk 16).
    /// Row 0: A..G (bits 0..=6). Row 1: H..N (bits 0..=6).
    /// Row 2: PON, CHI, KAN, RON, REACH (bits 0..=4). One means pressed.
    NeoGeoMahjong {
        rows: [u8; 3],
    },
    /// Reload the complete `MindLink` sensor word at the event tick.
    AtariMindLink {
        port: u32,
        word: u16,
    },
    /// Press a key of the cassette deck at the event tick: the Atari 2600
    /// Supercharger's tape. Movies and netplay record it like any other input.
    AtariTape(TapeKey),
    /// Retired: decoded, never sent (ADR-0069 §7.3).
    /// Initial normalized RTC seed/anchor at a Game Boy session's start cut
    /// (ADR-0025 §7.1). `seat` is `0` in standalone or `0`/`1` in a linked
    /// pair; `epoch_seconds` is the host-normalized Unix timestamp in seconds
    /// (`0` when unanchored).
    GbRtcStart {
        seat: u8,
        epoch_seconds: u64,
    },
    /// Retired: decoded, never sent (ADR-0069 §7.3).
    /// One stamped offline RTC catch-up delta applied on Game Boy reopen
    /// before first guest execution (ADR-0025 §7.1). `elapsed_seconds` is the
    /// clamped non-negative advance and `anchor_seconds` is the resulting
    /// normalized host epoch anchor.
    GbRtcAdvance {
        seat: u8,
        elapsed_seconds: u64,
        anchor_seconds: u64,
    },
    /// Two-axis tilt sample for a Game Boy accelerometer cartridge (MBC7,
    /// ADR-0025 §7.1). Each axis is signed 16-bit fixed-point normalized over
    /// `[-4g, +4g]` (`1/8192 g` per unit, saturating at the positive endpoint).
    GbTilt {
        seat: u8,
        x: i16,
        y: i16,
    },
    /// Sensor sample for a Game Boy Advance cartridge (ADR-0034): solar
    /// brightness (0 dark, 255 bright) and the 12-bit gyro and tilt ADC
    /// codes. Movies and netplay record it like any other input.
    GbaSensors {
        seat: u8,
        solar: u8,
        gyro_z: u16,
        tilt_x: u16,
        tilt_y: u16,
    },
    /// Normalized `128 × 112` L8 frame supplied to a Game Boy Pocket Camera
    /// cartridge as recorded data (ADR-0025 §7.1). Host acquisition and
    /// normalization never run in the core.
    GbCameraFrame {
        seat: u8,
        pixels: Box<[u8; GB_CAMERA_PIXELS]>,
    },
    Reset(ResetKind),
    DiscEjected(bool),
    DiscIndex(u32),
    Option {
        key: String,
        value: String,
    },
    /// Absolute CX52 controls and guest key and trigger levels.
    Atari5200(a5200::ControllerInput),
    /// Atari XEGS keyboard, console and controller levels, and jack swaps.
    Atari8Bit(a8::Input),
    /// Atari 7800 momentary Pause switch (active-low SWCHB D3).
    AtariPause {
        pressed: bool,
    },
    /// Plug `device` into Jaguar controller port 0 or 1 at the event tick,
    /// with no restart: 0 nothing, 1 pad, 2 Team Tap, 3 rotary, 4 rotary
    /// with the identifying diode, 5 ST mouse, 6 Amiga mouse, 7 Amiga mouse
    /// on an ST adapter. The mice fit port 1 only. The new device starts
    /// released. Movies record it like any other input.
    JagAttach {
        port: u32,
        device: u8,
    },
    /// Plug or unplug the pad in one Jaguar Team Tap socket (0..4). Its pads
    /// report through `TapPad` (`ea` false) and `JagTapKeypad`.
    JagTapSocket {
        port: u32,
        socket: u8,
        connected: bool,
    },
    /// The keypad of the pad in a Jaguar Team Tap socket, laid out as in
    /// `AtariKeypad`.
    JagTapKeypad {
        port: u32,
        socket: u8,
        rows: [u8; 4],
    },
    /// One card swiped through the Barcode Boy on the console `seat`. Refused
    /// without a reader there.
    GbBarcodeSwipe {
        seat: u8,
        digits: gb::BarcodeDigits,
    },
    /// The water column under the Pocket Sonar in the console `seat`, for its
    /// pings from here on. Refused for another cartridge.
    GbSonarProfile {
        seat: u8,
        samples: gb::SonarSamples,
    },
    /// The outside service of the Mobile Adapter GB on the console `seat`.
    /// Refused without an adapter there, and when the adapter does not wait for
    /// it.
    GbMobileService {
        seat: u8,
        event: gb::ServiceEvent,
    },
    /// An act at a Neo Geo cabinet or its memory card slot. Refused when the
    /// board has no such part, and with a time after the cut.
    NeoGeoCabinet(neogeo::CabinetAct),
    /// One dot-code strip pulled through the e-Reader of the console `seat`.
    /// The strip is named by its canonical form, never held here: `len` dots
    /// with this digest. Refused without a reader there, and when the host has
    /// not given the session the strip itself.
    GbaCardSwipe {
        seat: u8,
        len: u64,
        sha256: [u8; 32],
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OptionCategory {
    pub key: String,
    pub label: String,
    pub description: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OptionValue {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OptionDef {
    pub key: String,
    pub label: String,
    pub description: String,
    pub category: Option<String>,
    pub values: Vec<OptionValue>,
    pub default: String,
    pub takes_effect_on_load: bool,
    pub enhancement: Option<EnhancementClass>,
}

impl OptionDef {
    #[must_use]
    pub const fn allowed_in_integrity_mode(&self) -> bool {
        matches!(
            self.enhancement,
            Some(EnhancementClass::Configuration | EnhancementClass::FinalPresentation)
        )
    }
}

pub trait OptionSet {
    /// An option may be visible only under particular choices of a parent
    /// option, listed in the second string and separated by `|`. An option
    /// under a hidden parent is hidden too.
    fn visible_when(&self, _key: &str) -> Option<(&str, &str)> {
        None
    }
    /// Values initialized by an explicit transition in the edited layer.
    /// Read related values from that layer, including inherited choices.
    /// Apply these values before the triggering edit so a live session
    /// never activates a stale value from a previous selection.
    fn dependent_edits<'a>(
        &self,
        _key: &str,
        _to: &str,
        _current: &dyn Fn(&str) -> Option<&'a str>,
    ) -> Vec<(&str, String)> {
        Vec::new()
    }
    /// Whether a change of this option draws the held picture again: the last
    /// finished picture, which stays on the screen while the machine is
    /// paused. The default is right for an option that does not change what is
    /// drawn. A set that wraps another one passes the question on.
    fn redraws_held_picture(&self, _key: &str) -> bool {
        false
    }
    /// A stable, language-independent qualifier for a label whose English
    /// text depends on more than its keys: the option's label when `value`
    /// is `None`, else the label of that choice. A host that translates
    /// labels by key adds it to the lookup, so two wordings of one key
    /// translate apart (for example the supplied board of an export or a
    /// Japanese console). Never part of saved settings.
    fn label_context(&self, _key: &str, _value: Option<&str>) -> Option<&str> {
        None
    }
    fn categories(&self) -> &[OptionCategory];
    fn schema(&self) -> &[OptionDef];
    fn value(&self, key: &str) -> Option<&str>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PortDevice {
    /// A libretro device id, subclass bits included.
    pub id: u32,
    pub label: String,
}

pub trait PortSet {
    /// Safe Saturn keyboard admission capacity at the current cut, including queued events.
    fn keyboard_capacity(&self, _port: u32) -> usize {
        0
    }

    fn devices(&self, port: u32) -> &[PortDevice];
    fn device(&self, port: u32) -> Option<u32>;
    /// # Errors
    /// Returns an error for an unknown port or unsupported device.
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError>;

    /// The controls of the device now at `path`. `None` means that there is
    /// no device, or one that takes the older events only.
    fn controls(&self, _path: DevicePath) -> Option<&'static DeviceControls> {
        None
    }

    /// Alternate default bindings for the current orientation. Only the hints
    /// may differ from [`Self::controls`]. `None` uses the declared hints.
    fn binding_hints(&self, _path: DevicePath) -> Option<&'static DeviceControls> {
        None
    }

    /// The levels the machine holds now for that device, with 0 in the
    /// relative slots. The host reads it after a load, so that a stored knob
    /// does not jump.
    fn device_state(&self, _path: DevicePath) -> Option<DeviceInput> {
        None
    }

    /// The devices that the socket at `path` accepts.
    fn socket_devices(&self, _path: DevicePath) -> &[PortDevice] {
        &[]
    }

    /// The device that the socket at `path` holds now, by its id in
    /// [`Self::socket_devices`]. `None` means that there is no such socket.
    fn socket_device(&self, _path: DevicePath) -> Option<u32> {
        None
    }

    /// The keys of the device now at `path`. `None` means that there is no
    /// device, or one that has no keys or takes them from the older events.
    fn keys(&self, _path: DevicePath) -> Option<&'static DeviceKeys> {
        None
    }

    /// The keys the machine holds down now for that device.
    fn key_state(&self, _path: DevicePath) -> Option<KeySet> {
        None
    }
}

pub trait MediaControl {
    fn ejected(&self) -> bool;
    fn image_count(&self) -> u32;
    fn image_index(&self) -> u32;
    /// # Errors
    /// Returns an error if eject or insertion is refused.
    fn set_ejected(&mut self, ejected: bool) -> Result<(), ControlError>;
    /// # Errors
    /// Returns an error if selection is refused or the index is invalid.
    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError>;

    /// The cassette deck, for a family whose cartridge reads a tape. Other
    /// families have none.
    fn tape(&self) -> Option<TapeStatus> {
        None
    }

    /// Press a deck key at the current cut, as a timestamped input.
    ///
    /// # Errors
    /// `Unsupported` without a deck, `Refused` for a key the tape or the
    /// session cannot take now, such as a cue to a load that does not exist.
    fn tape_key(&mut self, _key: TapeKey) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }
}

/// A key of a cassette deck.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TapeKey {
    Play,
    Stop,
    /// Stop and return to the start of the tape.
    Rewind,
    /// Stop and go to the start of the load at this position in file order.
    /// Several loads on one tape may share a header ID, so the position, not
    /// the ID, selects.
    Cue(u32),
}

/// A cassette deck at one instant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TapeStatus {
    pub loads: u32,
    /// The load the tape was last cued to.
    pub selected: u32,
    pub playing: bool,
    /// Sample under the head.
    pub position: u64,
    pub length: u64,
    /// Samples per second.
    pub rate: u32,
    /// Times the guest has entered its loader, wrapping. A change asks the
    /// host to offer the next load.
    pub cues: u16,
    /// The load ID the guest asked for when it last entered the loader.
    pub requested_id: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlError {
    Unsupported,
    Invalid,
    Refused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryDescriptor {
    pub space: AddressSpace,
    pub start: u64,
    pub len: u64,
    pub read_only: bool,
    pub big_endian: bool,
}

pub trait MemoryMap {
    fn descriptors(&self) -> &[MemoryDescriptor];
    /// View valid while the session is borrowed.
    fn view(&self, region: usize) -> Option<&[u8]>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnhancementClass {
    Content,
    Configuration,
    MachineAltering,
    FinalPresentation,
    InformedPresentation,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IntegrityReport {
    pub options: Vec<(String, String)>,
    /// Registered hacks enabled for this session, whether or not they fired.
    pub hacks: Vec<String>,
    pub enhancements: Vec<EnhancementClass>,
}

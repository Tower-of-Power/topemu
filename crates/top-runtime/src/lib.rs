// SPDX-License-Identifier: MPL-2.0
//! Native core-thread runtime with timer and vsync pacing and a software-frame mailbox.
#![deny(unsafe_code)]
pub mod achievements;
pub mod attachment;
mod audio;
pub mod bench;
pub use audio::editor as editor_audio;
pub use audio::gba_gsf;
pub use audio::neogeo_soundtrack;
pub use audio::nes_nsf;
pub use audio::snes_spc;
mod clock;
pub mod config;
pub mod content;
pub mod content_key;
pub mod diagnostics;
mod driver;
pub use driver::slowdown::{ProfileOffer, ProfileReply, ProfileWatch};
mod events;
pub mod execution;
pub mod family;
pub mod gb;
pub mod gb_camera;
mod gb_mobile;
pub mod gb_quad;
pub mod gb_tilt;
pub mod gba_sensors;
pub mod gdb;
pub mod launch;
pub mod libretro;
pub use top_content::firmware;
mod bram_backup;
pub mod input;
mod io_worker;
#[cfg(target_os = "macos")]
mod macos_activity;
pub mod mdcd;
pub mod meganet;
pub mod megasd;
pub mod mld;
pub mod movie;
pub mod neogeo_desktop;
pub mod neogeo_store;
pub mod nes;
pub mod ngp_desktop;
pub mod ngp_store;
mod observe;
mod pacing;
pub mod packs;
mod pce_cd;
pub mod pcfx;
pub mod performance;
pub mod pro;
mod render_pool;
mod rewind_guard;
mod rewind_worker;
pub use family::saturn;
pub use render_pool::render_pool;
pub mod save_media;
pub mod save_names;
pub mod save_units;
mod session;
mod store_worker;
pub use session::Inspected;
pub mod slot;
pub mod snes;
pub mod start;
pub mod tdo;
pub mod thread_priority;
pub mod tool;
mod video;
pub mod x32cd;

pub use achievements::AchievementHook;
pub use audio::{
    AudioBand, AudioBufferTarget, AudioConfig, AudioDevice, AudioFamily, AudioMonitor, AudioOutput,
    AudioStatus, AudioTargetFallback, Balance, MasterVolume, NullAudioDevice, SeatMix, StereoFrame,
};
pub use clock::{BoxClock, Clock, MonotonicClock};
pub use content::{PceLaunchOptions, PceLiveOptions, PreparedPce};
pub use events::EventReceiver;
pub use io_worker::{
    A7800BatteryFile, atomic_replace, ngcd_card_is_blank, save_error_path,
    save_prepared_ngcd_card_if_blank,
};
pub use mdcd::{MdCdLaunch, PreparedMdCd, build_mdcd_session, companion_cue};
pub use neogeo_desktop::NeoGeoDesktop;
pub use neogeo_store::NeoGeoStore;
pub use ngp_desktop::{
    CartridgeFacts as NgpCartridgeFacts, CartridgeProblem as NgpCartridgeProblem, ConsoleOff,
    NgpDesktop, NgpLaunch, cartridge as ngp_cartridge, inspect_cartridge as ngp_inspect_cartridge,
};
pub use observe::{PacketIdentity, SharedObservation};
pub use pacing::{RefreshActivity, vsync_interval};
pub use pce_cd::PreparedPceCd;
pub use pcfx::{PcfxLaunch, PcfxRuntimeSession};
pub use rewind_guard::RewindState;
pub use rewind_worker::{CaptureKind, RewindActivity};
pub use session::{FieldCadence, FixedVsyncField, LinkedGgSession, RuntimeSession};
pub use tdo::{TdoLaunch, TdoRuntimeSession};
pub use top_core::pce::ld::{NEC_PAC_BIOS_LEN, NEC_PACS, NecPac, NecPacRegion, identify_nec_pac};
pub use top_core::pce::{
    PceAccessories, PceBase, PceController, PceDevice, PceError, PceProfile, PceRegion,
    cd::{CdBoard, CdUnit, FirmwareRole, GamesExpressHardwareError},
};
pub use top_session::pce::{
    PCE_AVENUE3_SWITCH_KEY, PCE_AVENUE6_MODE_KEY, PCE_LCD_KEY, PCE_RUN_AHEAD_KEY, PCE_TURBO_I_KEY,
    PCE_TURBO_II_KEY, PCE_VIEWPORT_KEY, PcePadSwitches, PceSaveDetach, PceSaveDetachReason,
    PceSaveStore, PceSession, PceViewport, pce_option_schema, pce_save_filename,
};
pub use top_session::{
    NEOGEO_BIOS_KEY, NEOGEO_BOARD_KEY, NEOGEO_CONTROLLER_KEY, NEOGEO_CROP_304_KEY,
    NEOGEO_DIP_CHUTES_KEY, NEOGEO_DIP_COMM_ID_KEY, NEOGEO_DIP_CONTROLLER_KEY,
    NEOGEO_DIP_FREE_PLAY_KEY, NEOGEO_DIP_FREEZE_KEY, NEOGEO_DIP_LINK_KEY, NEOGEO_DIP_SETTING_KEY,
    NEOGEO_FIXED_CLOCK, NEOGEO_IRRMAZE_TRACKBALL, NEOGEO_JOYPAD, NEOGEO_KIZUNA_4P, NEOGEO_MAHJONG,
    NEOGEO_MEMCARD_BYTES, NEOGEO_POPBOUNCE_DIAL, NEOGEO_REGION_KEY, NEOGEO_RTC_KEY,
    NEOGEO_RUN_AHEAD_KEY, NES_FAMILY_TRAINER_A, NES_FAMILY_TRAINER_B, NES_FOUR_SCORE, NES_HORI_4P,
    NES_JOYPAD, NES_PORT_KEYS, NES_PORT1_KEY, NES_PORT2_KEY, NES_POWER_PAD_A, NES_POWER_PAD_B,
    NES_SNES_MOUSE, NES_VAUS, NES_ZAPPER, NGCD_PROTECTION_OPTION_KEY, NGCD_SPEED_OPTION_KEY,
    NeoGeoAvailability, NeoGeoBoard, NeoGeoBoardVariant, NeoGeoBootError, NeoGeoCabinetBoot,
    NeoGeoCalendar, NeoGeoCardBoot, NeoGeoCardSlot, NeoGeoControllerKind, NeoGeoFirmware,
    NeoGeoFirmwareClass, NeoGeoFit, NeoGeoInput, NeoGeoOpenError, NeoGeoOpenRequest,
    NeoGeoPeripherals, NeoGeoReplayIdentity, NeoGeoRtcSeed, NeoGeoSaves, NeoGeoSession,
    NeoGeoStart, NeoGeoUpd4990a, NgcdFirmwareClass, NgcdReplayIdentity, NgcdSession,
    ResolvedNeoGeoSettings, ResolvedNgcdSettings, SNES_BOARD_KEY, SNES_IPL_KEY, SNES_JOYPAD,
    SNES_MULTITAP, SNES_PORT2_KEY, SNES_REGION_KEY, SNES_RUN_AHEAD_KEY, SNES_XBAND_KEYBOARD,
    SNES_XBAND_OFFLINE_MODEM_KEY, SnesBoot, SnesBootError, SnesCheatError, SnesFirmwareClass,
    SnesInputEvent, SnesNetplayError, SnesNetplayInput, SnesNetplayMismatch, SnesNetplayOutcome,
    SnesNetplayPolicy, SnesNetplaySession, SnesPeerIdentity, SnesPort2Input, SnesReplayIdentity,
    SnesResyncReason, SnesSaveKey, SnesSession, neogeo_open_saves, neogeo_option_schema,
    nes_option_schema, ngcd_card_filename, snes_option_schema, snes_pad_from_host_buttons,
};
pub use video::{FrameReceiver, PictureActivity};

use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use top_host_api::{
    DebugError, DeviceControls, DeviceInput, DevicePath, Effect, EventError, HostEvent, Level,
    PortSet, Rule, RuleId, StateError, StepUnit, StopReason, Time,
};
use top_session::{GuardError, PauseHandle};

#[derive(Debug)]
pub enum Command {
    NativeCapture,
    /// Replace the session's enabled cheat patches (session state).
    SetCheats(top_cheats::Patches),
    Palette(top_session::PaletteEdit),
    CapturePalettePixels(bool),
    /// Collect PC-FX audio/CD activity while a monitor panel is visible.
    CapturePcfxAudioCd(bool),
    CaptureEvents(Option<u64>),
    Performance(bool),
    RecordPerformance(Option<performance::recording::Sink>),
    /// Precise debugger pause at the next chunk cut.
    Pause,
    /// Player pause after finishing the current field.
    UserPause,
    /// The same pause for a notice over the game, taken at the next command
    /// admission (at most one field later). The reply says whether this
    /// command paused a running game, so the notice resumes only a pause it
    /// made.
    NoticePause,
    Resume,
    FastForward(bool),
    SetPlayback(PlaybackConfig),
    /// Change final device output gain, including audio already queued.
    SetMasterVolume(MasterVolume),
    /// Change the requested host ring target without restarting playback.
    SetAudioBufferTarget(AudioBufferTarget),
    RewindHold(bool),
    Input(HostEvent),
    /// Change the device attached to a zero-based core port.
    SetPortDevice {
        port: u32,
        device: u32,
    },
    /// Press or flip an Atari 2600 console switch from the next field cut.
    Console(input::ConsoleAction),
    /// The keys that the panel of a device with declared keys holds, until the
    /// next command for that device.
    PanelKeys {
        path: top_host_api::DevicePath,
        down: top_host_api::KeySet,
    },
    /// Put a declared control that stays at a value of the machine, set a
    /// latching switch, or press a button for a few fields with a value other
    /// than 0, from the next field.
    SetControl {
        path: top_host_api::DevicePath,
        control: &'static str,
        value: i32,
    },
    /// Perform an MVS cabinet or memory-card action on a running Neo Geo cartridge session.
    NeoGeoCabinet(NeoGeoCabinetAction),
    Save {
        label: String,
    },
    Load(Vec<u8>),
    UndoLoad,
    ImportCdBram(Vec<u8>),
    ExportCdBram,
    /// Replace a PC Engine save memory with the player's file.
    ImportPceSave(top_session::pce::PceSaveStore, Vec<u8>),
    /// The current bytes of a PC Engine save memory.
    ExportPceSave(top_session::pce::PceSaveStore),
    /// Copy the fitted PC-FX external backup card (FX-BMP).
    ExportPcfxCard,
    /// Replace the GBA cheat list, device codes included.
    SetGbaCheats(Box<top_cheats::gba::Program>),
    /// Put a memory card or another unit into its socket. This opens its file.
    /// [`HostEventKind::Attach`](top_host_api::HostEventKind::Attach) with
    /// device 0 takes it out (ADR-0070 §2.4).
    InsertUnit(Box<save_units::Unit>),
    /// Copy the last confirmed contents of a declared save medium, in the plain
    /// form that other programs read (ADR-0070 B5).
    ExportSave(top_host_api::SaveId),
    /// Read every clock of the machine, for the player. The answer is
    /// [`Reply::Clocks`]. A change is a
    /// [`HostEventKind::Clock`](top_host_api::HostEventKind::Clock).
    ReadClocks,
    /// *Keep these saves* (ADR-0070 T5): a medium that no longer goes to its
    /// file takes it again, with the present contents. What the file has goes
    /// to the backups first. An attached medium stays as it is.
    KeepSave(top_host_api::SaveId),
    /// Present card strips to the GBA e-Reader, one per scan, in order.
    SwipeGbaCards(Vec<top_session::gba::cards::Swipe>),
    Rewind {
        fields: usize,
    },
    SetRule(Rule),
    ReplaceRule(RuleId, Rule),
    ClearRule(RuleId),
    Step(StepUnit),
    BreakAtLabel(String),
    Workspace(top_host_api::WorkspaceCommand),
    TrackLastWriter(bool),
    SetKDebugConsole(bool),
    ClearKDebugConsole,
    SetIntegrityMode(bool),
    /// Replace the bindings the input view samples, from the next field.
    /// Without an input view this does nothing.
    SetBindings(Vec<input::Binding>),
    /// Replace multi-seat host control routing (`2..=8` seats) from the next field.
    SetSeatBindings {
        seats: u8,
        bindings: Vec<input::SeatBinding>,
    },
    ConfigureInput(Vec<input::Binding>, input::ProfileBindings),
    /// Run to the next field boundary or debugger stop while host-paused.
    /// The reply follows frame publication and any stop notification.
    RunField,
    /// Bind a live non-blocking loopback GDB stub for this Mega Drive session.
    StartGdb {
        addr: std::net::SocketAddr,
        config: gdb::GdbConfig,
    },
    /// Stop the live GDB stub, clear GDB-owned rules, and resume if GDB paused.
    StopGdb,
    /// Record or play a movie of a single game.
    Movie(movie::MovieCommand),
}

#[derive(Debug)]
pub enum Reply {
    NativeCapture(Option<Box<top_gfx::OwnedFrame>>),
    EventSymbols(Arc<top_probe::symbols::Symbols>),
    Done,
    /// Which cheat patch kinds the session can apply.
    Cheats(top_cheats::Support),
    State(Vec<u8>),
    /// Empty for a machine without a clock.
    Clocks(Vec<top_host_api::clock::ClockReading>),
    Rule(RuleId),
    /// The cut the pause was admitted at. Status may have moved on by the
    /// time the reply is read.
    Paused(Time),
    /// Whether `NoticePause` found the game running and paused it.
    NoticePaused(bool),
    /// Bound loopback address of the live GDB stub.
    Gdb(std::net::SocketAddr),
    /// A page of the paused input roll.
    Roll(Box<movie::RollPage>),
    /// A recording that ended, a saved roll, or a movie that was bound.
    Movie(Box<top_workbench::BenchMovie>),
}

#[derive(Debug)]
pub enum CommandError {
    Input(EventError),
    State(StateError),
    Load(GuardError),
    Debug(DebugError),
    Io(io::Error),
    MustBePaused,
    /// Hardcore pause request denied by the achievement hook's rate limiter.
    PauseRateLimited {
        frames_remaining: u32,
    },
    /// By the movie that is active, or of a movie command.
    Movie(movie::MovieRefusal),
}

impl From<movie::MovieRefusal> for CommandError {
    fn from(refusal: movie::MovieRefusal) -> Self {
        Self::Movie(refusal)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Discontinuity {
    Resume,
    Load,
    Rewind,
    PacingChanged,
    Slip { late: Duration },
}

#[derive(Debug)]
pub enum Event {
    Performance(Box<performance::LiveFrame>),
    Command {
        tag: u64,
        result: Result<Reply, CommandError>,
    },
    Stopped(StopReason),
    Discontinuity(Discontinuity),
    Effect(Effect),
    Levels(Vec<Level>),
    SaveFailed(io::Error),
    /// A declared save medium no longer goes to its file (ADR-0070 §2.5, §2.7).
    SaveDetached(top_session::save_set::SaveNotice),
    /// The console powered itself off, or its close ran out of time. Its last
    /// confirmed images are durable and the host can end the game.
    ConsoleOff(ConsoleOff),
    /// The Mega Net modem could not establish a call.
    MegaNetDialFailed(String),
    RewindCaptureFailed(StateError),
    InputFailed(EventError),
    /// A change in playback band, priming state or underrun count.
    Audio(AudioStatus),
    /// Hardware presentation requires a backend that owns the session's leases.
    HardwareFrameUnsupported,
    /// A known guest-software mistake that real hardware rejects. Each kind
    /// arrives at most once per session; emulation is unaffected.
    GuestDiagnostic(top_host_api::guest::GuestDiagnostic),
    /// What draws the frames, for a session that asked for the renderer of the
    /// host. It arrives with the first field, and again if the renderer stops.
    Renderer(top_session::dc::DrawnBy),
    /// A playback paused the machine.
    Movie(movie::MovieEvent),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PacingMode {
    #[default]
    Timer,
    Vsync,
    Unpaced,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FastForwardSpeed {
    Double,
    Triple,
    Quadruple,
    Octuple,
    #[default]
    Unlimited,
}

impl FastForwardSpeed {
    #[must_use]
    pub const fn multiplier(self) -> Option<u32> {
        match self {
            Self::Double => Some(2),
            Self::Triple => Some(3),
            Self::Quadruple => Some(4),
            Self::Octuple => Some(8),
            Self::Unlimited => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackConfig {
    /// `None` leaves it to the console (ADR-0071 §5.4).
    pub rewind_enabled: Option<bool>,
    pub rewind_seconds: u32,
    /// The most memory for stored machine state, pictures and ring entries.
    pub rewind_bytes: usize,
    pub fast_forward_speed: FastForwardSpeed,
}

impl PlaybackConfig {
    pub const REWIND_BYTES: usize = 512 << 20;
    /// The values that a player can choose for `rewind_bytes`, in MiB.
    pub const REWIND_MIB: [usize; 6] = [128, 256, 512, 1024, 2048, 4096];
    pub const MAX_REWIND_SECONDS: u32 = 120;

    /// Whether rewind can be on in a game that has not started: no console of
    /// today is off by default.
    #[must_use]
    pub fn may_rewind(&self) -> bool {
        self.rewind_enabled.unwrap_or(true)
    }
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            rewind_enabled: None,
            rewind_seconds: 10,
            rewind_bytes: Self::REWIND_BYTES,
            fast_forward_speed: FastForwardSpeed::Unlimited,
        }
    }
}

/// Disc-boot media reading. Sets are bounded to 99 members.
/// The member count is the no-disc index, matching `MediaControl`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdTrayStatus {
    pub open: bool,
    pub image_count: u32,
    pub image_index: u32,
}
impl CdTrayStatus {
    #[must_use]
    pub fn new(open: bool, count: u32, index: u32) -> Option<Self> {
        (count <= 99 && index <= count).then_some(Self {
            open,
            image_count: count,
            image_index: index,
        })
    }
    #[must_use]
    pub const fn state(self) -> (bool, u32, u32) {
        (self.open, self.image_count, self.image_index)
    }
}

/// What the ports hold at the published cut, and the levels of the devices that
/// declare their controls.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PortStatus {
    pub devices: [Option<u32>; Self::PORTS],
    pub levels: [Option<top_host_api::controls::DeviceInput>; Self::PORTS],
    /// What the sockets of the device in each port hold, socket 1 first. A
    /// unit behind another unit is not here.
    pub units: [[Option<u32>; Self::SOCKETS]; Self::PORTS],
    pub console: Option<top_host_api::controls::DeviceInput>,
    /// The declared control that the host pointer drives.
    pub pointer: Option<HostPointer>,
    /// The other default mapping that the session asks for, by port.
    pub hints: [Option<&'static top_host_api::DeviceControls>; Self::PORTS],
}

/// What the host pointer is for the machine: the first pointer that a device in
/// a port declares, by port (ADR-0065 §4.1). A device in a later port with the
/// same role and surface gets the same samples. A gun of the older events is
/// not here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostPointer {
    pub port: u32,
    pub role: top_host_api::controls::PointerRole,
    pub surface: top_host_api::controls::Surface,
}

impl HostPointer {
    /// The pointer of `controls`, for a device in `port`. The second pointer
    /// of a device has no host pointer yet.
    #[must_use]
    pub fn of(port: u32, controls: &top_host_api::DeviceControls) -> Option<Self> {
        controls.controls.iter().find_map(|control| {
            if let top_host_api::controls::ControlKind::Pointer {
                index: 0,
                role,
                surface,
            } = control.kind
            {
                Some(Self {
                    port,
                    role,
                    surface,
                })
            } else {
                None
            }
        })
    }
}

impl PortStatus {
    /// The most ports that a session is asked for.
    const PORTS: usize = 8;
    /// The most sockets of one device.
    const SOCKETS: usize = 8;

    #[must_use]
    pub fn read(ports: &dyn top_host_api::PortSet) -> Self {
        use top_host_api::DevicePath;
        let mut status = Self {
            console: ports.device_state(DevicePath::CONSOLE),
            pointer: (0..)
                .take(Self::PORTS)
                .find_map(|port| HostPointer::of(port, ports.controls(DevicePath::port(port))?)),
            ..Self::default()
        };
        for (port, (device, levels)) in (0..).zip(status.devices.iter_mut().zip(&mut status.levels))
        {
            *device = ports.device(port);
            *levels = ports.device_state(DevicePath::port(port));
        }
        for (port, hints) in (0..).zip(&mut status.hints) {
            *hints = ports.binding_hints(DevicePath::port(port));
        }
        for (port, units) in (0..).zip(&mut status.units) {
            for (socket, unit) in (1..).zip(units) {
                *unit = ports.socket_device(DevicePath {
                    port,
                    sockets: [socket, 0, 0],
                });
            }
        }
        status
    }

    /// The device in a port of the console, or in a socket of that device.
    #[must_use]
    pub fn device(&self, path: top_host_api::DevicePath) -> Option<u32> {
        if let [socket, 0, 0] = path.sockets
            && let Some(socket) = usize::from(socket).checked_sub(1)
        {
            let units = self.units.get(usize::try_from(path.port).ok()?)?;
            return *units.get(socket)?;
        }
        *self.devices.get(Self::port(path)?)?
    }

    /// The levels of the device in a port, or of the console itself.
    #[must_use]
    pub fn levels(
        &self,
        path: top_host_api::DevicePath,
    ) -> Option<top_host_api::controls::DeviceInput> {
        if path == top_host_api::DevicePath::CONSOLE {
            self.console
        } else {
            *self.levels.get(Self::port(path)?)?
        }
    }

    fn port(path: top_host_api::DevicePath) -> Option<usize> {
        (path.sockets[0] == 0)
            .then(|| usize::try_from(path.port).ok())
            .flatten()
    }
}

impl Status {
    /// How far back the rewind history goes. `None` without a history.
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // Shown with one decimal.
    pub fn rewind_seconds(&self) -> Option<f64> {
        let rate = self.content_rate?;
        let held = self.rewind_storage.0 > 0 || self.rewind_memory_limited;
        held.then(|| {
            let cuts = self.rewind_fields as f64 * f64::from(self.rewind_spacing.max(1));
            cuts * rate.denominator.get() as f64 / rate.numerator as f64
        })
    }
}

// Independent readings of one moment, not states of one machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Status {
    /// Disc-boot tray status: (open, image count, selected index); count means none.
    pub cd_tray: Option<CdTrayStatus>,
    pub video_accuracy_label: Option<&'static str>,
    pub port_one_device: Option<u32>,
    pub port_two_device: Option<u32>,
    /// Every port, and where the declared controls are.
    pub ports: PortStatus,
    /// What the controllers of the host do for the motors of the machine at
    /// the published cut. The levels stay while the game is paused, and the
    /// host silences its controllers then.
    pub rumble: input::HostRumble,
    /// Open in-play key pickers (ADR-0067 §5.3), published without a window at
    /// each picking player's side of the screen.
    pub key_pickers: input::KeyPickers,
    /// A live start key reached the machine and a controller moved afterwards.
    pub played_after_start_key: bool,
    /// The console switches of an Atari 2600 at the published cut.
    pub console: Option<top_session::ConsoleSwitches>,
    /// The first raster of the picture and its height, while a jack of an Atari
    /// 2600 or 7800 holds the light gun.
    pub xg1_window: Option<[u16; 2]>,
    /// The console switches of an Atari 7800 at the published cut.
    pub a7800_console: Option<top_session::a7800::ConsoleState>,
    /// Whether an Atari XEGS has its keyboard peripheral attached. `None`
    /// for every other system.
    pub a8_keyboard: Option<bool>,
    /// The cassette deck of an Atari 2600 Supercharger at the published cut.
    pub tape: Option<top_host_api::TapeStatus>,
    pub cut: Time,
    pub paused: bool,
    /// A user save can be encoded at `cut`. False at a stop inside a field,
    /// where a save is refused, and before the first field completes.
    pub slot_ready: bool,
    pub digests: Option<top_session::FrameDigests>,
    pub mld: Option<mld::Status>,
    /// The Jaguar bus count of the last completed field, while a monitor
    /// panel asks for it.
    pub jag_load: Option<top_host_api::JagLoadView>,
    pub gg_audio_focus: Option<top_session::GgSeat>,
    pub lynx_audio_focus: Option<top_session::LynxSeat>,
    pub integrity: bool,
    /// External/debug writes have been admitted in this session. Sticky across loads and rewind.
    pub debug_modified: bool,
    pub audio_enhanced: bool,
    pub debugger_armed: bool,
    /// Retained event epoch, capture generation and publication revision.
    pub event_version: Option<(u64, u64, u64)>,
    /// Registry bitset of hacks reached since the native game started or reset.
    pub fired_video_hacks: u32,
    /// Host deadline scheduled for the last completed run, when timer pacing is active.
    pub deadline: Option<Duration>,
    /// Content cadence reported by the running session.
    pub content_rate: Option<top_host_api::Ratio>,
    /// Current software geometry and exact A/V rates.
    pub av_info: Option<top_host_api::AvInfo>,
    pub video_rotation: top_gfx::Rotation,
    pub wswan_panel: Option<top_host_api::wswan::Panel>,
    pub pacing: PacingMode,
    /// Emulated seconds per host second, over the trailing host second.
    pub speed: f64,
    /// Timer-paced runs finishing after their deadline, including slips.
    pub missed_deadlines: u64,
    pub slips: u64,
    pub dropped_frames: u64,
    pub duplicated_frames: u64,
    pub pictures: PictureActivity,
    pub behaviour_epoch: Option<u32>,
    /// Number of older field boundaries available to rewind to.
    pub rewind_fields: usize,
    pub rewinding: bool,
    /// Number and bytes of retained cuts, including the keyframe prefix.
    pub rewind_storage: (usize, usize),
    pub rewind_memory_limited: bool,
    pub rewind_state: RewindState,
    /// How many fields lie between two retained cuts. Zero without a history.
    pub rewind_spacing: u32,
    /// Stays at zero on a bench, whose seats share one history.
    pub rewind_activity: RewindActivity,
    pub fast_forward: Option<FastForwardSpeed>,
    pub profile_offer: Option<ProfileOffer>,
    pub audio: AudioStatus,
    /// Consecutive save-RAM failures, reset on a successful write. Each
    /// failure produces a coalescible `Event::SaveFailed`. Retry delays
    /// double from one second up to one minute.
    pub save_failures: u64,
    /// Bound loopback address when a live GDB stub listener is active.
    pub gdb_addr: Option<std::net::SocketAddr>,
    /// Live Neo Geo cartridge cabinet and memory-card state.
    pub neogeo: Option<NeoGeoStatus>,
    /// The movie that records or plays.
    pub movie: Option<movie::MovieStatus>,
    /// Whether a recording can start.
    pub record_offer: movie::RecordOffer,
}

/// Live Neo Geo cabinet and memory-card snapshot published in [`Status`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent cabinet and card status flags.
pub struct NeoGeoStatus {
    pub is_mvs: bool,
    pub has_card_slot: bool,
    pub card_inserted: bool,
    pub card_write_protected: bool,
    pub saves_detached: bool,
    pub dips: u8,
    pub active_card_id: Option<[u8; 16]>,
    pub active_cabinet_id: Option<[u8; 16]>,
    pub active_slot: u8,
    pub slot_count: u8,
    pub led1: u8,
    pub led2: u8,
    pub marquee_lamp: Option<u8>,
}

/// Host command for Neo Geo MVS cabinet switches and memory-card management.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NeoGeoCabinetAction {
    Coin1,
    Coin2,
    Coin3,
    Coin4,
    NextGame,
    PrevGame,
    Test,
    Service,
    SetLiveDip {
        bit: u8,
        on: bool,
    },
    InsertCard {
        id: [u8; 16],
        sealed: Option<Vec<u8>>,
        expected_head: u64,
        write_protected: bool,
    },
    EjectCard,
    SetCardWriteProtect(bool),
    ExportCard,
    DetachSaves,
}

type MldOperation = Box<dyn FnOnce(Option<&mut top_session::mld::MldSession>) + Send>;

type DebugOperation = Box<dyn FnOnce(Result<&mut dyn top_host_api::Probe, CommandError>) + Send>;

type HostedMemoryRead = Box<dyn FnOnce(Option<top_libretro_host::HostedMemoryView<'_>>) + Send>;

type Inspection = Box<dyn FnOnce(Option<&dyn top_host_api::Probe>, Inspected) + Send>;

pub type EventPacket = std::sync::Weak<top_host_api::observe::ObservationPacket>;

/// What a device declares and the levels that the machine holds for it.
pub type DeviceReading = (&'static DeviceControls, DeviceInput);

fn read_device(ports: &dyn PortSet, path: DevicePath) -> Option<DeviceReading> {
    ports.controls(path).zip(ports.device_state(path))
}

enum Message {
    WatchProfile(Option<ProfileWatch>),
    AnswerProfile(ProfileOffer, bool, mpsc::Sender<ProfileReply>),
    Diagnostics(Option<diagnostics::Sink>),
    Command(u64, Command),
    Inspect(Inspection),
    Mld(MldOperation),
    Debug(DebugOperation),
    ReadEvents(mpsc::Sender<Option<EventPacket>>),
    Device(DevicePath, mpsc::Sender<Option<DeviceReading>>),
    HostedSnapshot(mpsc::Sender<Option<libretro::HostedCoreSnapshot>>),
    HostedMemory(HostedMemoryRead),
    SetVsync(Option<top_host_api::Ratio>),
    Presented(u64, top_gfx::PresentFeedback),
    CommitSave(mpsc::Sender<io::Result<()>>),
    Hold(mpsc::Sender<io::Result<bool>>),
    StartGdb {
        addr: std::net::SocketAddr,
        config: gdb::GdbConfig,
        reply: mpsc::Sender<Result<std::net::SocketAddr, CommandError>>,
    },
    StopGdb(mpsc::Sender<Result<(), CommandError>>),
    SerializeAchievementProgress(mpsc::Sender<Option<Vec<u8>>>),
    DeserializeAchievementProgress(Vec<u8>),
    /// Close the session. The sender is dropped as the core takes the
    /// message, before it writes the saves.
    Shutdown(mpsc::Sender<()>),
}

/// Callback observing canonical stereo PCM batches emitted by a session.
pub type PcmTap = Arc<dyn Fn(top_host_api::Ratio, &[StereoFrame]) + Send + Sync>;

/// What a runtime attaches besides its session. The default polls no
/// controls, plays into a 48 kHz [`NullAudioDevice`] and uses the default
/// bands of [`AudioConfig`].
pub struct RuntimeOptions {
    /// Bound controls, polled before each field.
    pub input: Option<input::Input>,
    /// Started on the core thread. It must not wait for a playback callback.
    pub audio_device: Box<dyn AudioDevice + Send>,
    /// Optional non-blocking observer for each canonical PCM batch produced by
    /// the core before host resampling.
    pub pcm_tap: Option<PcmTap>,
    pub audio: AudioConfig,
    pub playback: PlaybackConfig,
    /// Mega Net gateway URL or TCP address from the configuration. The
    /// `TOP_MEGANET_SERVER` environment variable overrides it; without
    /// either the modem dials [`meganet::DEFAULT_SERVER`].
    pub meganet_server: Option<String>,
    /// Optional non-blocking callback invoked when a new frame lands in the
    /// mailbox, coalesced until the consumer takes it.
    pub frame_wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Optional pure-Rust `RetroAchievements` hook invoked on confirmed frame
    /// cuts, idle ticks, resets, media swaps, and pause rate-limit queries.
    pub achievement_hook: Option<Box<dyn AchievementHook>>,
    /// Rows of the active-entry list that only the host knows: the patches of
    /// the content it started (ADR-0042 §2.4).
    pub content: Vec<top_host_api::wire::Entry>,
    /// Put the session on a bench instead of a thread of its own. The
    /// [`Runtime`] is then the handle of that seat. See [`bench`] for what a
    /// seat leaves to the bench.
    pub bench: Option<bench::Place>,
}

impl Default for RuntimeOptions {
    fn default() -> Self {
        Self {
            input: None,
            audio_device: Box::new(NullAudioDevice::default()),
            pcm_tap: None,
            audio: AudioConfig::default(),
            playback: PlaybackConfig::default(),
            meganet_server: None,
            frame_wake: None,
            achievement_hook: None,
            content: Vec::new(),
            bench: None,
        }
    }
}

/// The thread that runs a session.
enum Host {
    Core(thread::JoinHandle<io::Result<()>>),
    /// The thread of a bench, and how closing this seat went.
    Bench(thread::Thread, mpsc::Receiver<io::Result<()>>),
}

impl Host {
    fn unpark(&self) {
        match self {
            Self::Core(core) => core.thread().unpark(),
            Self::Bench(bench, _) => bench.unpark(),
        }
    }
}

/// The thread of a core that did not take the request to close.
///
/// It takes the request if it ever goes on, and then writes its saves.
pub struct LeftCore(Host);

impl LeftCore {
    /// Whether the session is gone, with its last save written.
    #[must_use]
    pub fn finished(&self) -> bool {
        match &self.0 {
            Host::Core(core) => core.is_finished(),
            Host::Bench(_, closed) => !matches!(closed.try_recv(), Err(mpsc::TryRecvError::Empty)),
        }
    }
}

/// What [`Runtime::shutdown_within`] came to.
pub struct Closing {
    /// The final host counters.
    pub status: Status,
    pub result: io::Result<()>,
    /// The core, when it did not take the request in time.
    pub left: Option<LeftCore>,
}

/// The error of a core that did not take a request in time.
fn unresponsive() -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        "The game did not respond and was left behind. Progress since its last save may be lost.",
    )
}

/// Whether a request was taken: its sender is dropped then. `None` waits for
/// as long as it takes.
fn taken(request: &mpsc::Receiver<()>, limit: Option<Duration>) -> bool {
    limit.is_none_or(|limit| {
        !matches!(
            request.recv_timeout(limit),
            Err(mpsc::RecvTimeoutError::Timeout)
        )
    })
}

pub struct Runtime {
    content_id: Arc<std::sync::OnceLock<top_content::ContentId>>,
    audio_monitor: AudioMonitor,
    commands: mpsc::Sender<Message>,
    events: EventReceiver,
    status: Arc<Mutex<Status>>,
    pause: Option<PauseHandle>,
    core: Option<Host>,
}

impl Runtime {
    /// The assembled media at power-on, if reported by this session.
    #[must_use]
    pub fn content_id(&self) -> Option<&top_content::ContentId> {
        self.content_id.get()
    }

    /// Set device output gain immediately, without waiting for a core cut.
    pub fn set_master_volume(&self, volume: MasterVolume) {
        self.audio_monitor.set_volume(volume);
    }

    #[must_use]
    pub fn audio_snapshot(&self) -> (usize, u64) {
        self.audio_monitor.snapshot()
    }

    /// Start paused. The factory runs on the core thread and receives any
    /// existing save-RAM file. Import those bytes before constructing a
    /// native session so its persistence baseline starts at the on-disk image.
    ///
    /// # Errors
    /// Returns errors starting either thread, reading save RAM or building the session.
    pub fn spawn<S: RuntimeSession + 'static>(
        clock: impl Clock + Send + 'static,
        save_path: Option<PathBuf>,
        create: impl FnOnce(Option<&[u8]>) -> io::Result<S> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with(clock, save_path, RuntimeOptions::default(), create)
    }

    /// Start paused with the given input provider, audio device and band
    /// settings. See [`RuntimeOptions`].
    ///
    /// # Errors
    /// Returns the same startup errors as [`Self::spawn`], and rejects
    /// invalid audio settings.
    pub fn spawn_with<S: RuntimeSession + 'static>(
        clock: impl Clock + Send + 'static,
        save_path: Option<PathBuf>,
        options: RuntimeOptions,
        create: impl FnOnce(Option<&[u8]>) -> io::Result<S> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with_auxiliary(
            clock,
            save_path.map(driver::SavePath::Regular),
            None,
            options,
            move |save, _| create(save),
        )
    }

    /// Start a prepared `HuCard` on the core thread, initially paused.
    ///
    /// # Errors
    /// Reports startup errors or a rejected PC Engine profile.
    pub fn spawn_pce(
        clock: impl Clock + Send + 'static,
        prepared: PreparedPce,
        options: RuntimeOptions,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with(clock, None, options, move |_| {
            prepared
                .boot(std::num::NonZeroU64::MIN)
                .map_err(|error| io::Error::other(format!("PC Engine launch: {error:?}")))
        })
    }

    /// Start a resolved PC Engine session with locked, shared physical save files.
    /// Use the same directory for `HuCard` and CD launches on the same hardware.
    ///
    /// # Errors
    /// Reports session construction, invalid save images and host I/O errors.
    pub fn spawn_pce_with_saves(
        clock: impl Clock + Send + 'static,
        save_dir: PathBuf,
        options: RuntimeOptions,
        create: impl FnOnce() -> io::Result<PceSession> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with_auxiliary(
            clock,
            Some(driver::SavePath::PceDirectory(save_dir)),
            None,
            options,
            move |_, _| create(),
        )
    }

    /// Load a trusted libretro core on the core thread and start paused.
    /// The save path, when supplied, holds the core's raw save RAM.
    ///
    /// # Errors
    /// Reports startup errors, including the wrapped libretro load error.
    #[cfg(any(unix, windows))]
    pub fn spawn_libretro(
        clock: impl Clock + Send + 'static,
        save_path: Option<PathBuf>,
        options: RuntimeOptions,
        launch: libretro::HostedLaunch,
    ) -> io::Result<(Self, FrameReceiver, libretro::HostedCoreSnapshot)> {
        let (send, receive) = mpsc::channel();
        let (runtime, frames) = Self::spawn_with(clock, save_path, options, move |initial| {
            let mut session = libretro::HostedRuntimeSession::open(&launch, initial)?;
            let _ = send.send(session.snapshot());
            Ok(session)
        })?;
        let snapshot = receive.recv().map_err(io_worker::worker_gone)?;
        Ok((runtime, frames, snapshot))
    }

    /// Start a CD composition with independent cartridge and regional BRAM stores.
    /// Both initial images are read before the session is published.
    /// # Errors
    /// Reports save I/O, invalid BRAM lengths, or session construction errors.
    pub fn spawn_with_bram<S: RuntimeSession + 'static>(
        clock: impl Clock + Send + 'static,
        save_path: Option<PathBuf>,
        bram_path: Option<PathBuf>,
        options: RuntimeOptions,
        create: impl FnOnce(Option<&[u8]>, Option<&[u8]>) -> io::Result<S> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        let auxiliary = bram_path.map(|path| (path, driver::AuxiliarySave::CdBram));
        Self::spawn_with_auxiliary(
            clock,
            save_path.map(driver::SavePath::Regular),
            auxiliary,
            options,
            create,
        )
    }

    /// Start a SNES session with separate SRAM and RTC battery files.
    ///
    /// # Errors
    /// Reports save I/O, audio configuration or session construction errors.
    pub fn spawn_snes(
        clock: impl Clock + Send + 'static,
        save_path: Option<PathBuf>,
        rtc_path: Option<PathBuf>,
        options: RuntimeOptions,
        create: impl FnOnce(Option<&[u8]>, Option<&[u8]>) -> io::Result<top_session::SnesSession>
        + Send
        + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        let auxiliary = rtc_path.map(|path| (path, driver::AuxiliarySave::SnesRtc));
        Self::spawn_with_auxiliary(
            clock,
            save_path.map(driver::SavePath::Regular),
            auxiliary,
            options,
            create,
        )
    }

    /// Start a Game Boy Advance with separate backup and cartridge clock
    /// files. The factory receives both before the session is published.
    ///
    /// # Errors
    /// Reports save I/O, audio configuration or session construction errors.
    pub fn spawn_gba(
        clock: impl Clock + Send + 'static,
        save_path: Option<PathBuf>,
        rtc_path: Option<PathBuf>,
        options: RuntimeOptions,
        create: impl FnOnce(Option<&[u8]>, Option<&[u8]>) -> io::Result<launch::gba::GbaDesktop>
        + Send
        + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        let auxiliary = rtc_path.map(|path| (path, driver::AuxiliarySave::GbaRtc));
        Self::spawn_with_auxiliary(
            clock,
            save_path.map(driver::SavePath::Regular),
            auxiliary,
            options,
            create,
        )
    }

    /// Start a Lynx with independent per-profile EEPROM and NVRAM files.
    /// The factory imports both files before the runtime publishes the session.
    ///
    /// # Errors
    /// Reports save I/O, invalid audio settings or launch errors.
    pub fn spawn_lynx(
        clock: impl Clock + Send + 'static,
        eeprom: Option<PathBuf>,
        nvram: Option<PathBuf>,
        options: RuntimeOptions,
        create: impl FnOnce(top_session::LynxInitialSaves<'_>) -> io::Result<top_session::LynxSession>
        + Send
        + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        if eeprom.is_some() && eeprom == nvram {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Lynx EEPROM and NVRAM require separate files",
            ));
        }
        Self::spawn_with_auxiliary(
            clock,
            eeprom.map(driver::SavePath::Regular),
            nvram.map(|path| (path, driver::AuxiliarySave::LynxNvram)),
            options,
            move |eeprom, nvram| create(top_session::LynxInitialSaves { eeprom, nvram }),
        )
    }

    /// Start an XBAND composition with independent modem and game battery files.
    ///
    /// # Errors
    /// Returns save I/O, audio configuration or session construction errors.
    pub fn spawn_with_xband<S: RuntimeSession + 'static>(
        clock: impl Clock + Send + 'static,
        modem_path: PathBuf,
        game_path: Option<PathBuf>,
        options: RuntimeOptions,
        create: impl FnOnce(Option<&[u8]>, Option<&[u8]>) -> io::Result<S> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        let auxiliary = game_path.map(|path| (path, driver::AuxiliarySave::XbandGame));
        Self::spawn_with_auxiliary(
            clock,
            Some(driver::SavePath::Regular(modem_path)),
            auxiliary,
            options,
            create,
        )
    }

    /// Start a native Neo Geo CD session using the board/strap's shared card.
    /// The factory receives the validated dense card bytes before boot.
    ///
    /// # Errors
    /// Reports card I/O, invalid length, or a factory that booted another profile or card.
    pub fn spawn_ngcd(
        clock: impl Clock + Send + 'static,
        save_dir: &std::path::Path,
        profile: top_core::ngcd::Profile,
        options: RuntimeOptions,
        create: impl FnOnce(
            Option<&[u8; top_core::ngcd::CARD_LEN]>,
        ) -> io::Result<top_session::NgcdSession>
        + Send
        + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        use top_core::ngcd::CARD_LEN;
        let path = save_dir.join(top_session::ngcd_card_filename(profile));
        Self::spawn_with_auxiliary(
            clock,
            Some(driver::SavePath::NgcdCard(path)),
            None,
            options,
            move |initial, _| {
                let initial = initial
                    .map(<&[u8; CARD_LEN]>::try_from)
                    .transpose()
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                let session = create(initial)?;
                if session.profile() != profile
                    || session.initial_card() != initial.unwrap_or(&[0; CARD_LEN])
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Neo Geo CD factory booted a different profile or card",
                    ));
                }
                Ok(session)
            },
        )
    }

    /// Start a native Neo Geo AES/MVS cartridge session.
    ///
    /// The session writes its cabinet, its card and its calendar itself
    /// ([`neogeo_desktop`]), so the workers for single files have nothing to do.
    ///
    /// # Errors
    /// Reports audio validation errors or any error returned by `create`.
    pub fn spawn_neogeo(
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        create: impl FnOnce() -> io::Result<NeoGeoDesktop> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with_auxiliary(clock, None, None, options, move |_, _| create())
    }

    fn spawn_with_auxiliary<S: RuntimeSession + 'static>(
        clock: impl Clock + Send + 'static,
        save_path: Option<driver::SavePath>,
        auxiliary: Option<(PathBuf, driver::AuxiliarySave)>,
        options: RuntimeOptions,
        create: impl FnOnce(Option<&[u8]>, Option<&[u8]>) -> io::Result<S> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with_auxiliaries(
            clock,
            save_path,
            [auxiliary, None],
            options,
            move |save, [aux, _]| create(save, aux),
        )
    }

    /// Common mailboxes for a core thread and both kinds of bench seat.
    fn channels(options: &mut RuntimeOptions) -> (Self, FrameReceiver, driver::Endpoints) {
        let (commands, inbox) = mpsc::channel();
        let (outbox, events) = events::channel();
        let (video, frames) = video::frames_with_wake(options.frame_wake.take());
        let status = Arc::new(Mutex::new(Status::default()));
        let endpoints = driver::Endpoints {
            inbox,
            input: options.input.take(),
            outbox,
            video,
            status: Arc::clone(&status),
            playback: options.playback,
            meganet_server: options.meganet_server.take(),
            achievement_hook: options.achievement_hook.take(),
            content: std::mem::take(&mut options.content),
        };
        let runtime = Self {
            content_id: Arc::default(),
            audio_monitor: AudioMonitor::detached(),
            commands,
            events,
            status,
            pause: None,
            core: None,
        };
        (runtime, frames, endpoints)
    }

    fn spawn_with_auxiliaries<S: RuntimeSession + 'static>(
        clock: impl Clock + Send + 'static,
        save_path: Option<driver::SavePath>,
        auxiliary: driver::AuxiliaryPaths,
        mut options: RuntimeOptions,
        create: impl FnOnce(Option<&[u8]>, [Option<&[u8]>; 2]) -> io::Result<S> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        options.audio.validate()?;
        let (mut runtime, frames, endpoints) = Self::channels(&mut options);
        // Both startup paths finish construction before returning the runtime.
        // Capture the immutable list once, outside the per-field status updates.
        let content_id = Arc::clone(&runtime.content_id);
        let create = move |save: Option<&[u8]>, aux: [Option<&[u8]>; 2]| {
            let session = create(save, aux)?;
            if let Some(id) = session.content_id() {
                let _ = content_id.set(id);
            }
            Ok(session)
        };
        if let Some(place) = options.bench {
            let (bench, closed) = place.install((save_path, auxiliary), create, endpoints)?;
            runtime.core = Some(Host::Bench(bench, closed));
            return Ok((runtime, frames));
        }
        let (starting, ready) = mpsc::sync_channel(0);
        let core = thread::Builder::new()
            .name("top-core".into())
            // A four-seat link composition builds its state by value; the
            // default 2 MiB is too small for it in an unoptimized build.
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                thread_priority::interactive();
                driver::start(
                    &clock,
                    (save_path, auxiliary),
                    create,
                    endpoints,
                    (options.audio_device, options.audio, options.pcm_tap),
                    &starting,
                )
            })?;
        let (pause, audio_monitor) = match ready.recv() {
            Ok(Ok(pause)) => pause,
            Ok(Err(error)) => {
                let _ = core.join();
                return Err(error);
            }
            Err(_) => {
                return Err(match core.join() {
                    Err(payload) => panicked(&*payload),
                    Ok(_) => io::Error::other("core thread exited during startup"),
                });
            }
        };
        runtime.core = Some(Host::Core(core));
        runtime.pause = pause;
        runtime.audio_monitor = audio_monitor;
        Ok((runtime, frames))
    }

    /// Enqueue a command and wake the core thread. The tag is echoed in its
    /// reply. `UserPause` finishes the native field; the debugger's `Pause`
    /// stops at the next chunk cut. The command queue then takes over.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn send(&self, tag: u64, command: Command) -> io::Result<()> {
        if let Some(pause) = &self.pause {
            match command {
                Command::Pause => pause.request(),
                // A notice waits for the next command admission instead, so
                // its reply can tell a running game from a paused one.
                // Under integrity mode, let the core thread check the pause
                // rate limiter before setting the field-boundary pause flag.
                Command::UserPause if !self.status().integrity => {
                    pause.request_field_boundary();
                }
                _ => {}
            }
        }
        self.send_message(Message::Command(tag, command))
    }

    /// Switch between timer and presenter-driven pacing at a core boundary.
    /// For synchronized pacing, consume frames with
    /// [`FrameReceiver::take_for_present`] and acknowledge each ticket after
    /// its swap. Return to timer pacing if the presenter becomes unavailable.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn set_vsync(&self, refresh: Option<top_host_api::Ratio>) -> io::Result<()> {
        self.send_message(Message::SetVsync(refresh))
    }

    /// Acknowledge a successfully presented packet by its mailbox ticket.
    /// The core may latch the next field's input at once, so publish what
    /// arrived during the swap first.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn presented(&self, ticket: u64, feedback: top_gfx::PresentFeedback) -> io::Result<()> {
        self.send_message(Message::Presented(ticket, feedback))
    }

    fn send_message(&self, message: Message) -> io::Result<()> {
        self.commands
            .send(message)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "core thread disconnected"))?;
        if let Some(core) = &self.core {
            core.unpark();
        }
        Ok(())
    }

    /// Read live hosted options and media information at a command boundary.
    /// Native sessions reply with no snapshot.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn hosted_snapshot(
        &self,
    ) -> io::Result<mpsc::Receiver<Option<libretro::HostedCoreSnapshot>>> {
        let (send, receive) = mpsc::channel();
        self.send_message(Message::HostedSnapshot(send))?;
        Ok(receive)
    }

    /// Read hosted memory between frames on the core thread. Only the
    /// requested result crosses the thread boundary. Native sessions pass
    /// `None` to the reader.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn inspect_hosted_memory<T: Send + 'static>(
        &self,
        read: impl FnOnce(Option<top_libretro_host::HostedMemoryView<'_>>) -> T + Send + 'static,
    ) -> io::Result<mpsc::Receiver<T>> {
        let (send, receive) = mpsc::channel();
        self.send_message(Message::HostedMemory(Box::new(move |view| {
            let _ = send.send(read(view));
        })))?;
        Ok(receive)
    }

    /// The declared controls of a device and the levels the machine holds,
    /// read at the next command boundary.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn device(&self, path: DevicePath) -> io::Result<mpsc::Receiver<Option<DeviceReading>>> {
        let (send, receive) = mpsc::channel();
        self.send_message(Message::Device(path, send))?;
        Ok(receive)
    }

    /// Poll the retained journal at a command boundary, including while paused.
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn read_events(&self) -> io::Result<mpsc::Receiver<Option<EventPacket>>> {
        let (send, receive) = mpsc::channel();
        self.send_message(Message::ReadEvents(send))?;
        Ok(receive)
    }

    /// Schedule a read of the core at its next command boundary. The receiver
    /// should be polled while draining runtime events, never waited on by the shell.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn inspect<T: Send + 'static>(
        &self,
        read: impl FnOnce(Option<&dyn top_host_api::Probe>, Inspected) -> T + Send + 'static,
    ) -> io::Result<mpsc::Receiver<T>> {
        let (sender, receiver) = mpsc::channel();
        self.commands
            .send(Message::Inspect(Box::new(move |probe, inspected| {
                let _ = sender.send(read(probe, inspected));
            })))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "core thread disconnected"))?;
        if let Some(core) = &self.core {
            core.unpark();
        }
        Ok(receiver)
    }

    /// Execute a Mega LD replay or movie operation at the next core boundary.
    /// A caller can pause playback to pin the cut, read a checkpoint, verify a
    /// movie or peer checkpoint, and submit confirmed inputs for the next field.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn with_mld<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut top_session::mld::MldSession) -> T + Send + 'static,
    ) -> io::Result<mpsc::Receiver<Option<T>>> {
        let (send, receive) = mpsc::channel();
        self.send_message(Message::Mld(Box::new(move |session| {
            let _ = send.send(session.map(operation));
        })))?;
        Ok(receive)
    }

    /// Run a debugger operation on a paused session, for a host that drives
    /// the whole probe contract (`topemu --mcp`). No emulated time passes
    /// inside it.
    ///
    /// The reply is `MustBePaused` while the core runs or rewinds,
    /// `Debug(Refused)` when the running profile forbids debugging, and
    /// `Debug(Unsupported)` for a session with no probe.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn with_probe<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut dyn top_host_api::Probe) -> T + Send + 'static,
    ) -> io::Result<mpsc::Receiver<Result<T, CommandError>>> {
        let (send, receive) = mpsc::channel();
        self.send_message(Message::Debug(Box::new(move |probe| {
            let _ = send.send(probe.map(operation));
        })))?;
        Ok(receive)
    }

    /// Capture the current Mega LD cut, state hash, and tagged MLD1/AUD1.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn mld_checkpoint(
        &self,
    ) -> io::Result<mld::Reply<Result<top_session::mld::Checkpoint, StateError>>> {
        self.with_mld(top_session::mld::MldSession::checkpoint)
    }

    /// Check a recorded movie or confirmed peer cut on the core thread.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn check_mld_replay(
        &self,
        identity: top_session::mld::ReplayIdentity,
        expected: top_session::mld::Checkpoint,
    ) -> io::Result<mld::Reply<Result<(), top_session::mld::ReplayError>>> {
        self.with_mld(move |session| session.check_replay(identity, expected))
    }

    /// Write the save RAM the core has not written yet, at the core's next
    /// command boundary, and report how that write went. Without a save
    /// file the reply is `Ok`. After a failure the pages stay dirty, so a
    /// later write retries them. With a save file and an active rewind hold,
    /// the reply is `WouldBlock` until the player selects a timeline.
    ///
    /// A host about to stop this runtime pauses it first and commits: the
    /// paused core changes nothing more, so [`Self::shutdown`] has no save
    /// left to write, and a failure arrives while the game can still run.
    /// Poll the receiver while draining events, as for [`Self::inspect`].
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn commit_save(&self) -> io::Result<mpsc::Receiver<io::Result<()>>> {
        let (sender, receiver) = mpsc::channel();
        self.send_message(Message::CommitSave(sender))?;
        Ok(receiver)
    }

    /// Pause in command order, end any rewind hold at the selected cut,
    /// and write the save RAM, so stopping this
    /// runtime later loses nothing. The reply says whether the core was
    /// running when it reached the hold: every command sent before it,
    /// such as the player's own Pause, Resume or frame step, has taken
    /// effect by then. Let the core run again only if it was running.
    ///
    /// A failed write is the reply's error, and the core is left as it was
    /// before the hold, running or paused. The pages stay dirty, as for
    /// [`Self::commit_save`]. Every event the core sent before the hold is
    /// in [`Self::events`] once the reply arrives. Poll the receiver while
    /// draining events.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn hold(&self) -> io::Result<mpsc::Receiver<io::Result<bool>>> {
        let (sender, receiver) = mpsc::channel();
        self.send_message(Message::Hold(sender))?;
        Ok(receiver)
    }

    /// Install or remove the run's opt-in diagnostic sink in command order.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn set_diagnostic_sink(&self, sink: Option<diagnostics::Sink>) -> io::Result<()> {
        self.send_message(Message::Diagnostics(sink))
    }

    /// Bind a non-blocking loopback GDB stub listener on the core thread for
    /// this Mega Drive session and return the bound address.
    ///
    /// Callers with an active event stream should drain [`Self::events`] (or
    /// send [`Command::StartGdb`] asynchronously) so a full 64-slot event
    /// outbox cannot block the core thread while waiting for this reply.
    ///
    /// # Errors
    /// Returns [`CommandError::Debug`] with [`DebugError::Unsupported`] for
    /// sessions with no GDB target (including Power Base Converter), or
    /// [`CommandError::Io`] if the bind fails or the core thread has exited.
    pub fn start_gdb(
        &self,
        addr: std::net::SocketAddr,
        config: gdb::GdbConfig,
    ) -> Result<std::net::SocketAddr, CommandError> {
        let (sender, receiver) = mpsc::channel();
        self.send_message(Message::StartGdb {
            addr,
            config,
            reply: sender,
        })
        .map_err(CommandError::Io)?;
        receiver.recv().map_err(|_| {
            CommandError::Io(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "core thread disconnected",
            ))
        })?
    }

    /// Stop the live GDB stub listener, clear every GDB-owned rule, and
    /// restore running if GDB paused the session.
    ///
    /// Callers with an active event stream should drain [`Self::events`] (or
    /// send [`Command::StopGdb`] asynchronously) so a full 64-slot event
    /// outbox cannot block the core thread while waiting for this reply.
    ///
    /// # Errors
    /// Returns [`CommandError::Io`] if the core thread has exited.
    pub fn stop_gdb(&self) -> Result<(), CommandError> {
        let (sender, receiver) = mpsc::channel();
        self.send_message(Message::StopGdb(sender))
            .map_err(CommandError::Io)?;
        receiver.recv().map_err(|_| {
            CommandError::Io(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "core thread disconnected",
            ))
        })?
    }

    /// Captures Softcore achievement progress as opaque sidecar bytes at the
    /// next core boundary without altering core savestate bytes. Returns
    /// `None` when integrity/Hardcore mode is active or no hook is attached.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn serialize_achievement_progress(&self) -> io::Result<mpsc::Receiver<Option<Vec<u8>>>> {
        let (sender, receiver) = mpsc::channel();
        self.send_message(Message::SerializeAchievementProgress(sender))?;
        Ok(receiver)
    }

    /// Restores Softcore achievement progress from opaque sidecar bytes at the
    /// next core boundary. Ignored when integrity/Hardcore mode is active or
    /// no hook is attached.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn deserialize_achievement_progress(&self, bytes: Vec<u8>) -> io::Result<()> {
        self.send_message(Message::DeserializeAchievementProgress(bytes))
    }

    /// Drain on every shell pump, including while paused or skipping drawing.
    /// Up to 64 events wait in FIFO order. Each new audio snapshot (speed
    /// band, priming, underruns), pacing slip or save failure replaces the
    /// previous undrained event of its kind at the tail. Read `status()`
    /// for current values and counts. When all slots are occupied and no
    /// report can be merged, the core waits for the shell to drain a slot.
    /// Shutdown releases a waiting core and discards further notifications.
    #[must_use]
    pub const fn events(&self) -> &EventReceiver {
        &self.events
    }

    #[must_use]
    pub fn status(&self) -> Status {
        *self
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Stop the core, flush pending save RAM, and join both threads.
    ///
    /// # Errors
    /// Returns a final save error or a core thread panic.
    pub fn shutdown(mut self) -> io::Result<()> {
        self.join(None).0
    }

    /// Stop the runtime and return its final host counters even if shutdown fails.
    pub fn shutdown_with_status(mut self) -> (Status, io::Result<()>) {
        let (result, _) = self.join(None);
        (self.final_status(), result)
    }

    /// Stop the core like [`Self::shutdown`], but leave one that does not take
    /// the request within `limit`. A core that took it is waited for until its
    /// saves are written, however long the disk needs.
    #[must_use]
    pub fn shutdown_within(mut self, limit: Duration) -> Closing {
        let (result, left) = self.join(Some(limit));
        Closing {
            status: self.final_status(),
            result,
            left,
        }
    }

    fn final_status(&self) -> Status {
        let mut status = self.status();
        status.audio.underruns = self.audio_snapshot().1;
        status
    }

    fn join(&mut self, limit: Option<Duration>) -> (io::Result<()>, Option<LeftCore>) {
        let Some(core) = self.core.take() else {
            return (Ok(()), None);
        };
        let (sender, request) = mpsc::channel();
        let _ = self.commands.send(Message::Shutdown(sender));
        self.events.close();
        core.unpark();
        if !taken(&request, limit) {
            return (Err(unresponsive()), Some(LeftCore(core)));
        }
        let result = match core {
            Host::Core(core) => core
                .join()
                .unwrap_or_else(|payload| Err(panicked(&*payload))),
            Host::Bench(_, closed) => closed
                .recv()
                .unwrap_or_else(|_| Err(io::Error::other("the bench thread is gone"))),
        };
        (result, None)
    }
}

/// A core-thread panic as an error the host can show. The event channel
/// disconnects when the thread dies, so the host learns of it from `events()`
/// or `send`; `shutdown` then returns the panic message.
fn panicked(payload: &(dyn std::any::Any + Send)) -> io::Error {
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string payload");
    io::Error::other(format!("core thread panicked: {message}"))
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.join(None);
    }
}

// A desktop can mirror the runtime's existing diagnostics to its current
// session log. The mirror receives messages with dial strings and network
// endpoints removed at the source.
static DIAGNOSTIC_LOG: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

pub fn set_diagnostic_log_sink(sink: fn(&str)) {
    let _ = DIAGNOSTIC_LOG.set(sink);
}

fn diagnostic_log(message: &str) {
    if let Some(sink) = DIAGNOSTIC_LOG.get() {
        sink(message);
    }
}

#[cfg(test)]
mod tests;

// The V810 program builder that the PC-FX tests of this crate share.
#[cfg(test)]
#[path = "../../../testroms/pcfx/v810.rs"]
mod v810_fixture;

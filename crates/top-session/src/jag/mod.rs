// SPDX-License-Identifier: MPL-2.0
//! Native Jaguar session. The board owns guest time and devices.
//! The session owns timed input, retained output and durable confirmation.

use alloc::{
    collections::{BTreeMap, VecDeque},
    string::String,
    sync::Arc,
    vec::Vec,
};
use core::num::{NonZeroU8, NonZeroU64};
use top_core::{
    CdMedia, Play, Slot, System, Tapped,
    jag::{
        Board, Cartridge, CartridgeFormat, ClockScale, Controller, Firmware, Jag, JagBootError,
        JagMachine, JagOptions, JagStandard, SaveImage, SaveKind, Sideload,
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DeviceKeys, DevicePath, EnhancementClass,
    EventError, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, IntegrityReport, KeySet,
    LayerTap, Level, MediaControl, MemoryMap, OptionCategory, OptionDef, OptionSet, PortDevice,
    PortSet, Probe, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError,
    StateSink, StateSource, StateToken, StopReason, Time, VideoOut, keys::admit_keys,
};

use crate::{
    PauseHandle, WriteAck, debug::byte_console::ByteConsole, md::NoMemory, profile::Callbacks,
};

mod blit_debug;
mod bus_debug;
mod cd_bios;
mod debug;
mod device_debug;
mod faults;
mod input;
mod keys;
mod metrics;
mod movie;
mod options;
mod presentation;
mod saves;
mod state;
mod stops;
mod timeline;
mod video_debug;

pub use debug::{DSP, DSP_SPACE, GPU, GPU_SPACE, TIMING_DEBUGGER_REQUIRES_EXACT};

pub use options::{
    CD_SPEED_CLAIM_REFUSAL, CD_SPEED_KEY, CLOCK_SCALE_CLAIM_REFUSAL, CLOCK_SCALE_KEY,
    DEVELOPMENT_BOARD_CLAIM_REFUSAL, EXECUTION_PROFILE_KEY, IDLE_LOOP_CLAIM_REFUSAL, IDLE_LOOP_KEY,
    JagReplayIdentity, OBJECT_RESOLUTION_CLAIM_REFUSAL, OBJECT_RESOLUTION_KEY,
    OPEN_BOOT_CLAIM_REFUSAL, ObjectResolution, PLAY_CLAIM_REFUSAL, SIDELOAD_CLAIM_REFUSAL,
    UNQUALIFIED_CLAIM_REFUSAL, option_schema,
};

pub use top_core::jag::{STATE_REQUIRES_EXACT, STATE_REQUIRES_OLDER_PLAY, STATE_REQUIRES_PLAY};

/// Stable identifier for host diagnostics on identity mismatch.
pub const STATE_SETTINGS: &str = "Jaguar board, firmware or machine options";
/// Stable identifier for a different starting EEPROM or flash image.
pub const STATE_SAVES: &str = "Jaguar initial save images";
/// Host presentation option. Use 0, 1 or 2 predicted fields.
pub const RUN_AHEAD_KEY: &str = "jag_run_ahead";

pub use keys::KEYPAD;
pub use movie::JagMovie;
pub use state::JagCheckpoint;

/// Encoder states one host motion event can queue per axis.
const MOTION_LIMIT: i32 = 64;

const INPUT_LIMIT: usize = 1024;
/// Integrity report key that labels an uploaded executable (ADR-0035).
pub const SIDELOAD_OPTION: &str = "jag-development-sideload";
/// The board around the cartridge image; standard when it is not reported.
pub const CARTRIDGE_BOARD_KEY: &str = "jag_cartridge_board";
type InputQueue = VecDeque<(Time, Input)>;
const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: true,
    determinism_claim: false,
    preserves_state_on_load_failure: true,
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Input {
    Reset,
    Pad {
        port: u8,
        buttons: u16,
    },
    /// Twelve keypad levels, packed as [`input::with_keypad`] reads them.
    Keypad {
        port: u8,
        keys: u16,
    },
    SocketPad {
        port: u8,
        socket: u8,
        buttons: u16,
    },
    SocketKeypad {
        port: u8,
        socket: u8,
        keys: u16,
    },
    Attach {
        port: u8,
        device: Controller,
    },
    Socket {
        port: u8,
        socket: u8,
        connected: bool,
    },
    /// Encoder motion and the mouse buttons held with it.
    Motion {
        port: u8,
        dx: i8,
        dy: i8,
        buttons: u8,
    },
    Tray(bool),
    Disc(Option<u16>),
    SkunkboardLine(Arc<[u8]>),
}

impl Input {
    fn skunkboard_line(bytes: &[u8]) -> Option<Self> {
        (bytes.len() <= top_core::jag::HOST_FILES_MAX_LINE_LEN
            && !bytes.iter().any(|b| matches!(b, 0 | b'\r' | b'\n')))
        .then(|| Self::SkunkboardLine(bytes.into()))
    }
}

#[derive(Clone, Copy)]
struct FieldRun {
    start: Time,
    count: u64,
    cap: u64,
}

/// The native session for a Jaguar cartridge or CD board.
pub struct JagSession {
    system: System<Jag>,
    recovery: Slot<JagMachine>,
    events: InputQueue,
    field: Option<FieldRun>,
    video: presentation::Video,
    pause: PauseHandle,
    private: bool,
    saves: [Option<saves::Journal>; 3],
    disc_count: u32,
    info: CoreInfo,
    /// Every device by its code; port 1 takes those before the mice.
    devices: [PortDevice; 8],
    /// The choices inside one Team Tap socket: empty (0) or controller (1).
    tap_devices: [PortDevice; 2],
    categories: Vec<OptionCategory>,
    options: Vec<OptionDef>,
    recording: Option<JagMovie>,
    playback: Option<movie::Playback>,
    instance: NonZeroU64,
    slot_owner: Arc<()>,
    slots: BTreeMap<[u8; 16], JagCheckpoint>,
    next_slot: u64,
    history: Option<timeline::Timeline>,
    run_ahead: Option<NonZeroU8>,
    object_resolution: ObjectResolution,
    draws: presentation::objects::Journal,
    prediction: Option<timeline::Prediction>,
    debug: stops::Debug,
    /// Text from the program, while someone wants it.
    console: Option<ByteConsole>,
    profiling: Option<Callbacks>,
}

impl JagSession {
    /// Mark where the following fields spend their host time. A field that a
    /// debugger observes keeps all of it in the enclosing scheduler stage.
    pub fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.profiling = hooks;
    }

    /// Start a new interval of Play fallback measurements.
    #[cfg(feature = "jag-play-stats")]
    pub fn start_play_fallback_stats(&mut self) {
        self.system.jag_start_play_fallback_stats();
    }

    /// Play fallback measurements since collection began.
    #[cfg(feature = "jag-play-stats")]
    #[must_use]
    pub fn play_fallback_stats(&self) -> Option<top_core::jag::PlayFallbackStats> {
        self.system.jag_play_fallback_stats()
    }

    /// Start a new interval of Play blitter fallback measurements.
    #[cfg(feature = "jag-play-stats")]
    pub fn start_blitter_fallback_stats(&mut self) {
        self.system.jag_start_blitter_fallback_stats();
    }

    /// Play blitter fallback measurements since collection began.
    #[cfg(feature = "jag-play-stats")]
    #[must_use]
    pub fn blitter_fallback_stats(&self) -> Option<top_core::jag::BlitterFallbackStats> {
        self.system.jag_blitter_fallback_stats()
    }

    /// Start the resolved firmware with an optional native cartridge image.
    ///
    /// # Errors
    /// The cartridge geometry or core state allocation was refused.
    pub fn boot(
        firmware: Firmware,
        cartridge: Option<&[u8]>,
        seed: u64,
        instance: NonZeroU64,
        label: &str,
        device_labels: &[String; 8],
    ) -> Result<Self, JagBootError> {
        let cartridge = cartridge
            .map(|bytes| Cartridge::parse(bytes, CartridgeFormat::Raw))
            .transpose()?;
        Self::boot_cartridge(firmware, cartridge, seed, instance, label, device_labels)
    }

    /// Start with explicitly resolved retail cartridge media.
    ///
    /// # Errors
    /// Core state allocation failed.
    pub fn boot_cartridge(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        seed: u64,
        instance: NonZeroU64,
        label: &str,
        device_labels: &[String; 8],
    ) -> Result<Self, JagBootError> {
        Self::boot_with_discs(
            firmware,
            cartridge,
            Arc::from([]),
            seed,
            instance,
            label,
            device_labels,
        )
    }

    /// Start a CD session with the first admitted image inserted.
    ///
    /// # Errors
    /// The firmware profile, media set or core allocation was refused.
    pub fn boot_with_discs(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        discs: Arc<[CdMedia]>,
        seed: u64,
        instance: NonZeroU64,
        label: &str,
        device_labels: &[String; 8],
    ) -> Result<Self, JagBootError> {
        Self::boot_with_options(
            firmware,
            cartridge,
            discs,
            seed,
            instance,
            (label, device_labels),
            JagOptions::default(),
        )
    }

    /// Start a session with immutable options resolved for this launch.
    ///
    /// # Errors
    /// The core refused the firmware, media set, or a requested option.
    pub fn boot_with_options(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        discs: Arc<[CdMedia]>,
        seed: u64,
        instance: NonZeroU64,
        (label, device_labels): (&str, &[String; 8]),
        options: JagOptions,
    ) -> Result<Self, JagBootError> {
        let disc_count = u32::try_from(discs.len()).map_err(|_| JagBootError::CdMedia)?;
        let cd_override_available = JagOptions::cd_override_available(&firmware);
        let system =
            System::jag_power_on_with_options(firmware, cartridge, discs, seed, instance, options)?;
        Ok(Self::with_system(
            system,
            disc_count,
            cd_override_available,
            label,
            device_labels,
            instance,
        ))
    }

    /// Start a development ROM that will receive an explicit executable upload.
    ///
    /// # Errors
    /// The firmware is a retail row, an option is unavailable or core state
    /// allocation failed.
    pub fn boot_sideload(
        firmware: Firmware,
        sideload: Sideload,
        seed: u64,
        instance: NonZeroU64,
        (label, device_labels): (&str, &[String; 8]),
        options: JagOptions,
    ) -> Result<Self, JagBootError> {
        let cd_override_available = JagOptions::cd_override_available(&firmware);
        let system = System::jag_power_on_sideload(firmware, sideload, seed, instance, options)?;
        Ok(Self::with_system(
            system,
            0,
            cd_override_available,
            label,
            device_labels,
            instance,
        ))
    }

    fn with_system(
        system: System<Jag>,
        disc_count: u32,
        cd_override_available: bool,
        label: &str,
        device_labels: &[String; 8],
        instance: NonZeroU64,
    ) -> Self {
        let options = system.jag_options();
        let saves = SaveKind::ALL.map(|kind| system.jag_save_image(kind).map(saves::Journal::new));
        let board = system.jag_profile().board;
        let (categories, options) =
            options::schema(options, board == Board::Cd, cd_override_available);
        let recovery = system.slot();
        Self {
            categories,
            options,
            recording: None,
            playback: None,
            instance,
            slot_owner: Arc::new(()),
            slots: BTreeMap::new(),
            next_slot: 0,
            history: None,
            run_ahead: None,
            object_resolution: ObjectResolution::default(),
            draws: presentation::objects::Journal::default(),
            prediction: None,
            console: system.jag_sends_text().then(ByteConsole::default),
            system,
            recovery,
            events: VecDeque::new(),
            field: None,
            video: presentation::Video::default(),
            pause: PauseHandle::default(),
            private: false,
            saves,
            disc_count,
            info: CoreInfo {
                name: label.into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: alloc::vec![if board == Board::Cart { "jag" } else { "jagcd" }.into()],
                content_types: alloc::vec!["j64".into(), "rom".into()],
            },
            devices: core::array::from_fn(|code| PortDevice {
                id: u32::try_from(code).unwrap_or_default(),
                label: device_labels[code].clone(),
            }),
            tap_devices: [
                PortDevice {
                    id: 0,
                    label: device_labels[usize::from(Controller::Empty as u8)].clone(),
                },
                PortDevice {
                    id: 1,
                    label: device_labels[usize::from(Controller::Pad as u8)].clone(),
                },
            ],
            debug: stops::Debug::default(),
            profiling: None,
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.system.jag_timebase().ticks_per_second()).unwrap_or(NonZeroU64::MIN)
    }

    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }

    /// Explain a red screen observed after the retail firmware logo.
    #[must_use]
    pub fn red_boot_screen_diagnostic(&self) -> Option<&'static str> {
        self.system.jag_red_boot_screen_diagnostic()
    }

    /// The fitted device's initial length, for the host's durable store.
    #[must_use]
    pub fn save_len(&self, kind: SaveKind) -> Option<usize> {
        self.system
            .jag_save_image(kind)
            .map(|image| image.bytes.len())
    }

    /// Install a persisted image in the private device before starting it.
    ///
    /// # Errors
    /// The image is incompatible with the fitted device or power-on cut.
    pub fn initialize_save(&mut self, kind: SaveKind, bytes: &[u8]) -> Result<(), StateError> {
        if self.private || self.recording.is_some() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        if self.save_len(kind) != Some(bytes.len()) || !self.system.jag_seed_save(kind, bytes) {
            return Err(StateError::Incompatible);
        }
        let image = self
            .system
            .jag_save_image(kind)
            .ok_or(StateError::Incompatible)?;
        self.saves[kind as usize] = Some(saves::Journal::new(image));
        Ok(())
    }

    /// Borrow the newest confirmed image for an atomic durable write.
    pub fn save_offer(&mut self, kind: SaveKind) -> Option<SaveImage<'_>> {
        self.saves[kind as usize].as_mut()?.offer()
    }

    pub fn acknowledge_save(&mut self, kind: SaveKind, generation: u64, ack: WriteAck) {
        if let Some(journal) = &mut self.saves[kind as usize] {
            journal.acknowledge(generation, ack);
        }
    }

    pub fn detach_save(&mut self, kind: SaveKind) {
        if let Some(journal) = &mut self.saves[kind as usize] {
            journal.detach();
        }
    }

    fn finish_saves(&mut self, phase: ExecutionPhase) {
        if self.private {
            return;
        }
        for kind in SaveKind::ALL {
            if let Some(journal) = &mut self.saves[kind as usize]
                && let Some(image) = self.system.jag_save_image(kind)
            {
                journal.completed(phase, image);
            }
        }
    }

    fn next_input(&self) -> Option<(Time, Input)> {
        self.playback
            .as_ref()
            .map_or_else(|| self.events.front().cloned(), movie::Playback::next)
    }

    fn apply_inputs(&mut self) {
        let cut = self.cut();
        while let Some((at, input)) = self.next_input() {
            if at != cut {
                break;
            }
            if let Some(playback) = &mut self.playback {
                playback.cursor += 1;
            } else {
                self.events.pop_front();
                if let Some(movie) = &mut self.recording {
                    movie.events.push((at, input.clone()));
                }
            }
            match input {
                Input::SkunkboardLine(line) => {
                    // Space was reserved at submission. A malformed recording
                    // cannot displace a pending line on the board.
                    let _ = self.system.jag_skunkboard_queue_input(&line);
                }
                Input::Pad { port, buttons } => self.apply_buttons(port, 0, buttons),
                Input::Keypad { port, keys } => self.apply_keypad(port, 0, keys),
                Input::SocketPad {
                    port,
                    socket,
                    buttons,
                } => {
                    if self.system.jag_controller(port) == Controller::TeamTap {
                        self.apply_buttons(port, socket, buttons);
                    }
                }
                Input::SocketKeypad { port, socket, keys } => {
                    if self.system.jag_controller(port) == Controller::TeamTap {
                        self.apply_keypad(port, socket, keys);
                    }
                }
                Input::Attach { port, device } => {
                    let _ = self.system.jag_attach(port, device);
                }
                Input::Socket {
                    port,
                    socket,
                    connected,
                } => {
                    let _ = self.system.jag_attach_socket(port, socket, connected);
                }
                Input::Motion {
                    port,
                    dx,
                    dy,
                    buttons,
                } => {
                    self.system.jag_move(port, dx.into(), dy.into());
                    self.system.jag_set_mouse_buttons(port, buttons);
                }
                Input::Reset => {
                    let _ = self.system.jag_schedule_reset(at);
                }
                Input::Tray(open) => {
                    if let Some((_, disc)) = self.system.jag_cd_tray() {
                        self.system.jag_set_cd_tray(open, disc);
                    }
                }
                Input::Disc(disc) => {
                    if let Some((open, _)) = self.system.jag_cd_tray() {
                        self.system.jag_set_cd_tray(open, disc);
                    }
                }
            }
        }
    }

    fn apply_buttons(&mut self, port: u8, socket: u8, buttons: u16) {
        let held = self.system.jag_socket_pad(port, socket);
        let pad = input::with_buttons(held, buttons);
        self.system.jag_set_socket_pad(port, socket, pad);
    }

    fn apply_keypad(&mut self, port: u8, socket: u8, keys: u16) {
        let held = self.system.jag_socket_pad(port, socket);
        let pad = input::with_keypad(held, keys);
        self.system.jag_set_socket_pad(port, socket, pad);
    }

    /// The device of a port once the inputs at the current cut apply.
    fn requested_controller(&self, port: u8) -> Controller {
        let cut = self.cut();
        self.events.iter().take_while(|(at, _)| *at == cut).fold(
            self.system.jag_controller(port),
            |held, (_, input)| match *input {
                Input::Attach { port: at, device } if at == port => device,
                _ => held,
            },
        )
    }

    /// Occupied Team Tap sockets of a port once the inputs at the current cut
    /// apply, one bit each (bits 0..=3).
    fn requested_sockets(&self, port: u8) -> u8 {
        let cut = self.cut();
        let mut device = self.system.jag_controller(port);
        let mut sockets = self.system.jag_sockets(port);
        for (_, input) in self.events.iter().take_while(|(at, _)| *at == cut) {
            match *input {
                Input::Attach {
                    port: at,
                    device: next,
                } if at == port && next != device => {
                    device = next;
                    sockets = if next == Controller::TeamTap { 0x0f } else { 0 };
                }
                Input::Socket {
                    port: at,
                    socket,
                    connected,
                } if at == port && device == Controller::TeamTap && socket < 4 => {
                    if connected {
                        sockets |= 1 << socket;
                    } else {
                        sockets &= !(1 << socket);
                    }
                }
                _ => {}
            }
        }
        sockets
    }

    /// Held keypad bits of one port/socket once the inputs at the current cut
    /// apply.
    fn requested_keypad(&self, port: u8, socket: u8) -> u16 {
        let cut = self.cut();
        let mut device = self.system.jag_controller(port);
        let mut connected_now = (self.system.jag_sockets(port) & (1 << socket)) != 0;
        let mut keys = input::keypad_mask(self.system.jag_socket_pad(port, socket));
        for (_, input) in self.events.iter().take_while(|(at, _)| *at == cut) {
            match *input {
                Input::Attach {
                    port: at,
                    device: next,
                } if at == port && next != device => {
                    device = next;
                    connected_now = next == Controller::TeamTap;
                    keys = 0;
                }
                Input::Socket {
                    port: at,
                    socket: s,
                    connected,
                } if at == port && device == Controller::TeamTap && s == socket => {
                    if connected != connected_now {
                        connected_now = connected;
                        keys = 0;
                    }
                }
                Input::Keypad {
                    port: at,
                    keys: next,
                } if at == port && socket == 0 => {
                    keys = next;
                }
                Input::SocketKeypad {
                    port: at,
                    socket: s,
                    keys: next,
                } if at == port && device == Controller::TeamTap && s == socket => {
                    keys = next;
                }
                _ => {}
            }
        }
        keys
    }

    fn push_keys_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        down: KeySet,
    ) -> Result<(), EventError> {
        admit_keys(&*self, self.cut(), at, path, &down)?;
        let port = jag_port(path.port)?;
        let keys = u16::try_from(down.0[0] & 0x0fff).unwrap_or(0);
        let input = match path.sockets {
            [0, 0, 0] => Input::Keypad { port, keys },
            [socket @ 1..=4, 0, 0] => Input::SocketKeypad {
                port,
                socket: socket - 1,
                keys,
            },
            _ => return Err(EventError::Unsupported),
        };
        if self.events.len() == INPUT_LIMIT {
            return Err(EventError::Full);
        }
        let cut = self.cut();
        let insert = self
            .events
            .partition_point(|(previous, _)| previous.edge <= cut.edge);
        self.events.insert(insert, (cut, input));
        self.debug.invalidate_resume();
        Ok(())
    }

    fn requested_tray(&self) -> (bool, Option<u16>) {
        let mut tray = self.system.jag_cd_tray().unwrap_or_default();
        for (at, input) in &self.events {
            if *at != self.cut() {
                break;
            }
            match *input {
                Input::Tray(open) => tray.0 = open,
                Input::Disc(disc) => tray.1 = disc,
                _ => {}
            }
        }
        tray
    }

    fn media_input(&mut self, kind: HostEventKind) -> Result<(), ControlError> {
        self.push_event(HostEvent { at: None, kind })
            .map_err(|error| match error {
                EventError::Unsupported => ControlError::Unsupported,
                EventError::Full | EventError::Refused => ControlError::Refused,
                EventError::Past => ControlError::Invalid,
            })
    }

    fn stopped(&self, target: Time) -> RunOutcome {
        RunOutcome::Stopped(StopReason {
            cut: self.cut(),
            stops: Vec::new(),
            device_errors: Vec::new(),
            step_pending: self.debug.step_pending(),
            field_target: target,
            field_finalized: false,
        })
    }

    fn locate_stops(&self, stops: &mut [top_host_api::DebugStop]) {
        for stop in stops {
            stop.location = match stop.detail {
                top_host_api::StopDetail::Instruction { pc }
                | top_host_api::StopDetail::HandlerEntry { pc, .. } => self
                    .instruction(stop.source, pc)
                    .ok()
                    .map(|(location, _)| location),
                _ => self.location(stop.source).ok(),
            };
        }
    }

    fn advance(&mut self, ctl: RunControl, audio: &mut dyn top_host_api::AudioSink) -> RunOutcome {
        self.debug.retain_faults = ctl.phase == ExecutionPhase::Retained;
        self.advance_field(ctl, audio, false, self.run_ahead.is_none())
    }

    #[allow(clippy::too_many_lines)]
    fn advance_field(
        &mut self,
        ctl: RunControl,
        audio: &mut dyn top_host_api::AudioSink,
        predicting: bool,
        displayed: bool,
    ) -> RunOutcome {
        let start = self.cut();
        let movie_end = self.playback.as_ref().map(|playback| playback.movie.end());
        if start.edge == u64::MAX - 1
            || movie_end == Some(start)
            || (self.recording.is_some() && ctl.phase != ExecutionPhase::Retained)
        {
            return self.stopped(start);
        }
        let initial_count = self.system.jag_fields_completed();
        let cap = start
            .edge
            .saturating_add(2 * self.system.jag_nominal_field_ticks())
            .min(u64::MAX - 1);
        let cap = movie_end.map_or(cap, |end| cap.min(end.edge));
        let visible =
            ctl.video && displayed && (predicting || ctl.phase == ExecutionPhase::Retained);
        let scale = self.object_resolution.scale().filter(|_| visible);
        if self.field.is_none() && self.draws.scale != scale {
            self.draws.begin(scale);
        }
        if !visible || self.profiling.is_some() || self.debug.active() || self.integrity_mode() {
            self.draws.scale = None;
        }
        let field = *self.field.get_or_insert(FieldRun {
            start,
            count: initial_count,
            cap,
        });
        let mut audio = presentation::Audio(ctl.audio.then_some(audio));
        self.private |= ctl.phase != ExecutionPhase::Retained;
        self.video
            .enable(ctl.video, self.system.jag_timebase().system_period());
        loop {
            let from = self.cut();
            let candidate = self.system.jag_field_candidate().edge;
            let target = Time::jag(candidate.max(from.edge.saturating_add(1)).min(field.cap));
            if (!predicting && self.pause.take_debug_pause()) || from.edge >= field.cap {
                return self.stopped(target);
            }
            self.apply_inputs();
            // Debugger pausing occurs at deterministic exclusive subcuts.
            let quantum = self.system.jag_nominal_field_ticks() / 64;
            let mut end = target.edge.min(from.edge.saturating_add(quantum));
            if let Some((next, _)) = self.next_input() {
                end = end.min(next.edge);
            }
            let end = Time::jag(end);
            let (end, mut stops) = if self.debug.active() {
                let pending_input = self.next_input().is_some_and(|(next, _)| next == end);
                self.debug.begin(end, pending_input);
                let Ok(cut) = self.system.jag_run_debug_until_av(
                    end,
                    &mut self.recovery,
                    &mut self.debug,
                    &mut self.video,
                    &mut audio,
                ) else {
                    return self.stopped(target);
                };
                (cut, self.debug.finish(cut))
            } else {
                if !predicting {
                    self.debug.idle();
                }
                let result = if self.draws.scale.is_some() {
                    let mut exec = Tapped {
                        obs: presentation::objects::Tap(&mut self.draws),
                        hooks: (),
                    };
                    self.system.jag_run_until_av(
                        &mut exec,
                        end,
                        &mut self.recovery,
                        &mut self.video,
                        &mut audio,
                    )
                } else if let Some(hooks) = self.profiling {
                    self.system.jag_run_profiled_until_av(
                        hooks,
                        end,
                        &mut self.recovery,
                        &mut self.video,
                        &mut audio,
                    )
                } else {
                    self.system.jag_run_until_av(
                        &mut Play,
                        end,
                        &mut self.recovery,
                        &mut self.video,
                        &mut audio,
                    )
                };
                let top_core::RunOutcome::Reached(cut) = result else {
                    return self.stopped(target);
                };
                (cut, Vec::new())
            };
            self.collect_text(ctl.phase);
            self.locate_stops(&mut stops);
            let complete = self.system.jag_fields_completed() > field.count;
            if complete || end.edge >= field.cap {
                self.video.finish(
                    field,
                    end,
                    complete,
                    self.system.jag_profile().region,
                    &self.draws,
                );
                self.draws.finish(predicting);
                if !predicting {
                    let _ = self.pause.take_field_pause();
                }
                if complete {
                    self.finish_saves(ctl.phase);
                }
                self.field = None;
                if stops.is_empty() {
                    return RunOutcome::FrameDone;
                }
            }
            if !stops.is_empty() {
                return RunOutcome::Stopped(StopReason {
                    cut: end,
                    stops,
                    device_errors: Vec::new(),
                    step_pending: self.debug.step_pending(),
                    field_target: target,
                    field_finalized: complete,
                });
            }
        }
    }

    /// Keep the text of a run that stays, and drop that of a predicted one.
    fn collect_text(&mut self, phase: ExecutionPhase) {
        let text = self.video.text.drain(..);
        let Some(console) = self
            .console
            .as_mut()
            .filter(|_| phase == ExecutionPhase::Retained)
        else {
            return;
        };
        for (edge, byte) in text {
            // The makers' console clears its screen on a form feed.
            let byte = if byte == 0x0c { b'\n' } else { byte };
            console.byte(Time::jag(edge), byte);
        }
    }

    fn enqueue_input(&mut self, at: Time, input: Input) -> Result<(), EventError> {
        if self.events.len() == INPUT_LIMIT {
            return Err(EventError::Full);
        }
        let insert = self
            .events
            .partition_point(|(previous, _)| previous.edge <= at.edge);
        if matches!(input, Input::Reset) {
            self.debug.search = None;
        }
        self.events.insert(insert, (at, input));
        self.debug.invalidate_resume();
        Ok(())
    }

    fn event_cut(&self, requested: Option<Time>) -> Result<Time, EventError> {
        let current = self.cut();
        let at = requested.unwrap_or(current);
        if !self.system.jag_timebase().is_live(at) {
            return Err(EventError::Unsupported);
        }
        if at.edge < current.edge {
            return Err(EventError::Past);
        }
        self.system.jag_turn_cut(at).ok_or(EventError::Unsupported)
    }
}

fn fast_report() -> top_host_api::ExecutionReport {
    let (version, clocks) = top_core::jag::PLAY_SCHEDULE;
    crate::execution::fast_report("jag-play", version, &clocks.to_be_bytes())
}

impl CoreSession for JagSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        use top_core::jag::ExecutionProfile;
        Some(match self.system.jag_options().execution {
            ExecutionProfile::Exact => top_host_api::ExecutionReport::EXACT,
            ExecutionProfile::Play => fast_report(),
        })
    }

    fn local_play_only(&self) -> bool {
        self.system.jag_options().execution != top_core::jag::ExecutionProfile::Exact
    }

    fn lighter_execution(&self) -> Option<top_host_api::ExecutionAlternative> {
        (self.system.jag_options().execution == top_core::jag::ExecutionProfile::Exact).then(|| {
            crate::execution::fast_alternative(fast_report(), &["execution-fast-note-jag"])
        })
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        if self.local_play_only() {
            &SessionCaps {
                probe: false,
                ..CAPS
            }
        } else {
            &CAPS
        }
    }

    fn av_info(&self) -> AvInfo {
        let pal = self.system.jag_profile().region == JagStandard::Pal;
        let fps = if pal { 50 } else { 60 };
        let fps = match self.system.jag_options().clock_scale {
            ClockScale::Stock => presentation::ratio(fps, NonZeroU64::MIN),
            ClockScale::FiveFour => {
                presentation::ratio(fps * 5, NonZeroU64::new(4).unwrap_or(NonZeroU64::MIN))
            }
        };
        let (width, height) = self
            .video
            .size()
            .unwrap_or((320, if pal { 288 } else { 240 }));
        let maximum = presentation::MAX
            * match self.object_resolution {
                ObjectResolution::Native => 1,
                ObjectResolution::Two => 2,
                ObjectResolution::Four => 4,
            };
        AvInfo {
            width,
            height,
            max_width: maximum.max(width),
            max_height: maximum.max(height),
            aspect: presentation::ASPECT,
            fps,
            sample_rate: presentation::PCM_RATE,
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        self.system.jag_cd_tray().is_some().then_some(self)
    }
    fn memory(&self) -> &dyn MemoryMap {
        &NoMemory
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if self.playback.is_some() {
            return Err(EventError::Refused);
        }
        // `Keys` runs its own `admit_keys` checks (ADR-0067 N2).
        if let HostEventKind::Keys { path, down } = event.kind {
            return self.push_keys_event(event.at, path, down);
        }
        let at = self.event_cut(event.at)?;
        let kind = event.kind;
        let input = match kind {
            HostEventKind::Option { key, value }
                if key == OBJECT_RESOLUTION_KEY && at == self.cut() =>
            {
                let resolution = ObjectResolution::parse(&value).ok_or(EventError::Unsupported)?;
                return self
                    .set_object_resolution(resolution)
                    .map_err(|_| EventError::Refused);
            }
            HostEventKind::Option { key, value } if key == RUN_AHEAD_KEY && at == self.cut() => {
                let depth = match value.as_str() {
                    "0" => None,
                    "1" => NonZeroU8::new(1),
                    "2" => NonZeroU8::new(2),
                    _ => return Err(EventError::Unsupported),
                };
                return self.set_run_ahead(depth).map_err(|_| EventError::Refused);
            }
            HostEventKind::Pad { port, buttons } => Input::Pad {
                port: jag_port(port)?,
                buttons,
            },
            HostEventKind::AtariKeypad { port, rows } => Input::Keypad {
                port: jag_port(port)?,
                keys: input::keypad_keys(rows).ok_or(EventError::Unsupported)?,
            },
            HostEventKind::TapPad {
                ea: false,
                port,
                socket,
                buttons,
            } if socket < 4 => Input::SocketPad {
                port: jag_port(port)?,
                socket,
                buttons,
            },
            HostEventKind::JagTapKeypad { port, socket, rows } if socket < 4 => {
                Input::SocketKeypad {
                    port: jag_port(port)?,
                    socket,
                    keys: input::keypad_keys(rows).ok_or(EventError::Unsupported)?,
                }
            }
            HostEventKind::JagAttach { port, device } => {
                let port = jag_port(port)?;
                Input::Attach {
                    port,
                    device: Controller::from_code(device)
                        .filter(|device| device.fits(port))
                        .ok_or(EventError::Unsupported)?,
                }
            }
            HostEventKind::JagTapSocket {
                port,
                socket,
                connected,
            } if socket < 4 => Input::Socket {
                port: jag_port(port)?,
                socket,
                connected,
            },
            HostEventKind::Mouse {
                port,
                dx,
                dy,
                buttons,
            } => Input::Motion {
                port: jag_port(port)?,
                dx: motion(dx),
                dy: motion(dy),
                buttons: buttons & 3,
            },
            HostEventKind::Reset(ResetKind::Soft) => Input::Reset,
            HostEventKind::DiscEjected(open) if self.system.jag_cd_tray().is_some() => {
                Input::Tray(open)
            }
            HostEventKind::DiscIndex(index) if self.system.jag_cd_tray().is_some() => {
                if index > self.disc_count {
                    return Err(EventError::Unsupported);
                }
                Input::Disc(
                    (index < self.disc_count).then(|| u16::try_from(index).unwrap_or_default()),
                )
            }
            _ => return Err(EventError::Unsupported),
        };
        self.enqueue_input(at, input)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let result = self.advance(ctl, out.audio);
        let predicted = ctl.video
            && ctl.phase == ExecutionPhase::Retained
            && result == RunOutcome::FrameDone
            && self.run_ahead.is_some_and(|depth| self.predict(depth));
        out.video = if predicted {
            self.prediction
                .as_ref()
                .and_then(|prediction| prediction.video.frame())
                .map_or(VideoOut::None, VideoOut::Software)
        } else if ctl.video
            && (result == RunOutcome::FrameDone
                || matches!(&result, RunOutcome::Stopped(reason) if reason.field_finalized))
        {
            self.video
                .frame()
                .map_or(VideoOut::None, VideoOut::Software)
        } else {
            VideoOut::None
        };
        result
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        if ctx == StateContext::Netplay && self.local_play_only() {
            return Err(StateError::Refused);
        }
        if ctx == StateContext::SameInstanceManaged {
            return self.save_managed();
        }
        self.save_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        if ctx == StateContext::Netplay && self.local_play_only() {
            return Err(StateError::Refused);
        }
        match (ctx, src) {
            (StateContext::SameInstanceManaged, StateSource::Managed(token)) => {
                self.load_managed(token)
            }
            (StateContext::SameInstanceManaged, _) | (_, StateSource::Managed(_)) => {
                Err(StateError::Unsupported)
            }
            (_, StateSource::Bytes(bytes)) => self.load_bytes(ctx, bytes),
        }
    }

    fn release_state(&mut self, token: StateToken) {
        if let StateToken::Managed(token) = token {
            self.slots.remove(&token);
        }
    }

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let options = self.system.jag_options();
        let mut report = IntegrityReport {
            options: options::values(options)
                .into_iter()
                .filter(|&(key, _)| {
                    key != CD_SPEED_KEY || self.system.jag_profile().board == Board::Cd
                })
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
            ..IntegrityReport::default()
        };
        if self.system.jag_is_sideload() {
            report.options.push((SIDELOAD_OPTION.into(), "on".into()));
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        if let Some(board) = options::development_board(self.system.jag_cartridge_board()) {
            report
                .options
                .push((CARTRIDGE_BOARD_KEY.into(), board.into()));
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        if self.system.jag_uses_dev_host() {
            let service = if self.system.jag_host_files_generation().is_some() {
                "files"
            } else {
                "console"
            };
            report
                .options
                .push(("jag_development_host".into(), service.into()));
        }
        if self.object_resolution != ObjectResolution::Native {
            report
                .enhancements
                .push(EnhancementClass::InformedPresentation);
            report.options.push((
                OBJECT_RESOLUTION_KEY.into(),
                self.object_resolution.key().into(),
            ));
        }
        if let Some(depth) = self.run_ahead {
            report
                .enhancements
                .push(EnhancementClass::InformedPresentation);
            report.options.push((
                RUN_AHEAD_KEY.into(),
                alloc::string::ToString::to_string(&depth),
            ));
        }
        if options.idle_loop_skip {
            report.hacks.push("HACK-0030".into());
        }
        if options::option_claim_refusal(options).is_some() {
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        report
    }
    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.debug
            .faults
            .as_deref_mut()
            .map_or_else(Vec::new, faults::Faults::take)
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        if self.local_play_only() || self.integrity_mode() {
            None
        } else {
            Some(self)
        }
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl MediaControl for JagSession {
    fn ejected(&self) -> bool {
        self.requested_tray().0
    }

    fn image_count(&self) -> u32 {
        self.disc_count
    }

    fn image_index(&self) -> u32 {
        self.requested_tray().1.map_or(self.disc_count, u32::from)
    }

    fn set_ejected(&mut self, open: bool) -> Result<(), ControlError> {
        self.media_input(HostEventKind::DiscEjected(open))
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        if index > self.disc_count {
            return Err(ControlError::Invalid);
        }
        self.media_input(HostEventKind::DiscIndex(index))
    }
}

impl OptionSet for JagSession {
    fn categories(&self) -> &[OptionCategory] {
        &self.categories
    }
    fn schema(&self) -> &[OptionDef] {
        &self.options
    }
    fn value(&self, key: &str) -> Option<&str> {
        if key == OBJECT_RESOLUTION_KEY {
            return Some(self.object_resolution.key());
        }
        if key == RUN_AHEAD_KEY {
            return match self.run_ahead.map(NonZeroU8::get) {
                None => Some("0"),
                Some(1) => Some("1"),
                Some(2) => Some("2"),
                _ => None,
            };
        }
        self.options
            .iter()
            .any(|entry| entry.key == key)
            .then_some(())?;
        options::values(self.system.jag_options())
            .into_iter()
            .find_map(|(name, value)| (key == name).then_some(value))
    }
}

impl PortSet for JagSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        match port {
            0 => &self.devices[..usize::from(Controller::MouseSt as u8)],
            1 => &self.devices,
            _ => &[],
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        let port = jag_port(port).ok()?;
        Some(u32::from(self.requested_controller(port) as u8))
    }

    /// Plug a device in at the current cut, as a recorded input: the machine
    /// is never rebuilt.
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.devices(port).iter().all(|d| d.id != device) {
            return Err(ControlError::Unsupported);
        }
        if self.device(port) == Some(device) {
            return Ok(());
        }
        let device = u8::try_from(device).map_err(|_| ControlError::Invalid)?;
        self.media_input(HostEventKind::JagAttach { port, device })
    }

    fn socket_devices(&self, path: DevicePath) -> &[PortDevice] {
        let Ok(port) = jag_port(path.port) else {
            return &[];
        };
        if matches!(path.sockets, [1..=4, 0, 0])
            && self.requested_controller(port) == Controller::TeamTap
        {
            &self.tap_devices
        } else {
            &[]
        }
    }

    fn socket_device(&self, path: DevicePath) -> Option<u32> {
        let port = jag_port(path.port).ok()?;
        let [socket @ 1..=4, 0, 0] = path.sockets else {
            return None;
        };
        if self.requested_controller(port) != Controller::TeamTap {
            return None;
        }
        let connected = self.requested_sockets(port) & (1 << (socket - 1)) != 0;
        Some(u32::from(connected))
    }

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        let port = jag_port(path.port).ok()?;
        match (self.requested_controller(port), path.sockets) {
            (Controller::Pad | Controller::Rotary | Controller::RotaryId, [0, 0, 0]) => {
                Some(&keys::KEYPAD)
            }
            (Controller::TeamTap, [socket @ 1..=4, 0, 0])
                if self.requested_sockets(port) & (1 << (socket - 1)) != 0 =>
            {
                Some(&keys::KEYPAD)
            }
            _ => None,
        }
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        self.keys(path)?;
        let port = jag_port(path.port).ok()?;
        let socket = match path.sockets {
            [0, 0, 0] => 0,
            [socket @ 1..=4, 0, 0] => socket - 1,
            _ => return None,
        };
        Some(KeySet([
            u64::from(self.requested_keypad(port, socket) & 0x0fff),
            0,
            0,
            0,
        ]))
    }
}

fn jag_port(port: u32) -> Result<u8, EventError> {
    u8::try_from(port)
        .ok()
        .filter(|&port| port < 2)
        .ok_or(EventError::Unsupported)
}

fn motion(states: i32) -> i8 {
    i8::try_from(states.clamp(-MOTION_LIMIT, MOTION_LIMIT)).unwrap_or_default()
}

#[cfg(test)]
mod tests;

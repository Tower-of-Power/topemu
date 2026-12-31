// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, sync::Arc, vec};
use core::num::{NonZeroU16, NonZeroU64};
use top_core::cartridge::sms::{Board, SgWiring, tablet::Pen};
use top_core::{
    Play, Slot, System, av,
    sms::{
        DOT_PERIOD, LINE_TICKS, SOURCE_WIDTH, ScContact, ShutterEye, Sms, SmsDebugExt, SmsExt,
        SmsInput, SmsMachine, SmsOutput, SmsPort, SmsPortInput, SmsStateExt, VideoAperture,
    },
};
use top_host_api::controls::{
    ControlKind, ControlSpec, DeviceControls, Hint, PointerRole, Surface as PointerSurface,
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DeviceKeys, DevicePath, EventError, FrameOutputs,
    HostEvent, HostEventKind, IntegrityReport, KeySet, LayerTap, Level, MediaControl, MemoryMap,
    OptionSet, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome,
    SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time,
    VideoOut, keys::admit_keys,
};

use crate::{
    Capture, NativeSession, SMS_3D_KEY, SMS_ANAGLYPH_COLOUR_KEY, SMS_GLASSES_KEY, SMS_PADDLE,
    SMS_PHASER, SMS_SPORTS_PAD, SMS_SWAP_EYES_KEY, SessionSystem, SmsSettings, Surface,
    debug::sms::SmsDebugger,
    md::event_error,
    persistence::SaveRam,
    system::{SAMPLE_RATE, stopped},
    video::stereo::EyeHistory,
};

mod keys;
mod replay;
mod rewind;
pub use keys::{SC_KEYBOARD, SC_RESET};
pub(crate) use rewind::SmsHistory;

/// The cartridge connector follows the two pad ports in the host API.
pub const SG_TABLET_PORT: u32 = 2;
/// Libretro pointer device class.
pub const SG_TABLET_ID: u32 = 6;
pub static SG_TABLET: DeviceControls = DeviceControls {
    key: "sg-tablet",
    controls: &[ControlSpec {
        key: "pen",
        label: "Pen",
        kind: ControlKind::Pointer {
            index: 0,
            role: PointerRole::Position,
            surface: PointerSurface::Own {
                width: 256,
                height: 192,
            },
        },
        hint: Hint::None,
    }],
    motors: &[],
};

/// Native Master System or Game Gear session.
///
/// [`ResetKind::Soft`] reapplies the selected boot mode while retaining the
/// cartridge, battery SRAM, PCM clock, and the devices and held buttons at the
/// controller ports. The physical SMS1 Reset button is a separate pad sample.
/// Construct a new session for [`ResetKind::PowerOn`].
pub type SmsSession = NativeSession<Sms>;

pub struct SmsStaging {
    tablet_port: Option<PortDevice>,
    recovery: Slot<SmsMachine>,
    ceiling: Slot<SmsMachine>,
    pub(crate) debug: SmsDebugger,
    output: SmsOutput,
    opening: Option<(u16, u16, u64)>,
    pub(crate) speaker: Option<Level>,
    pub(crate) states: crate::state::SmsStates,
    pub(crate) saves: SaveRam,
    pub(crate) memory: crate::memory::SmsMemory,
    pub(crate) partial: Option<(SmsInterval, av::FieldPrefix)>,
    pub(crate) eyes: EyeHistory,
    /// The picture a rewind went back to, shown until a field runs.
    pub(crate) rewound: Option<Arc<crate::HostedRewindPicture>>,
}

#[derive(Clone, Copy)]
pub struct SmsInterval {
    start: u64,
    end: u64,
    complete: bool,
}

impl SessionSystem for System<Sms> {
    type Composition = Sms;
    type Interval = SmsInterval;
    type Staging = SmsStaging;
    type Media = ();
    type Settings = SmsSettings;

    fn install_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.set_cheats(patches)
    }

    fn apply_cheats_field(&mut self, patches: &top_cheats::Patches) -> bool {
        self.apply_cheat_ram(patches)
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn predict_field(&self) -> Option<(Time, SmsInterval)> {
        let cut = self.cut().edge;
        let field_ticks = self.sms_board().field_ticks();
        let start = cut - (cut - self.sms_field_origin()) % field_ticks;
        let end = start.checked_add(field_ticks)?;
        Some((
            Time::md(end),
            SmsInterval {
                start,
                end,
                complete: start == cut,
            },
        ))
    }

    fn field_info(&self, index: u64, interval: SmsInterval) -> av::FieldInfo {
        av::FieldInfo {
            index,
            complete: interval.complete,
            aperture: av::Aperture::FullRaster,
            standard: if self.sms_board().is_pal() {
                av::VideoStandard::Pal
            } else {
                av::VideoStandard::Ntsc
            },
            start: interval.start,
            end: interval.end,
            parity: av::Parity::Progressive,
            aligned: true,
            start_cut: None,
        }
    }

    fn audio_position(&self) -> u64 {
        self.sms_audio_position()
    }

    fn staging(&self, (): ()) -> SmsStaging {
        SmsStaging {
            tablet_port: self
                .sms_session_identity()
                .discrete
                .filter(|id| id.wiring == Board::sg(SgWiring::Tablet))
                .map(|_| PortDevice {
                    id: SG_TABLET_ID,
                    label: "Sega Graphic Board (GB-800)".into(),
                }),
            recovery: self.slot(),
            ceiling: self.slot(),
            debug: SmsDebugger::default(),
            output: SmsOutput::for_board(self.sms_board()),
            opening: None,
            speaker: speaker_level(self),
            states: crate::state::SmsStates::new(self),
            saves: SaveRam::new(self.sms_save_bytes()),
            memory: crate::memory::SmsMemory::new(self),
            partial: None,
            eyes: EyeHistory::default(),
            rewound: None,
        }
    }

    fn play(
        &mut self,
        target: Time,
        staging: &mut SmsStaging,
        video: &mut impl av::FrameSink,
        audio: &mut impl av::AudioSink,
    ) -> Result<(), StopReason> {
        use top_core::RunOutcome::{Reached, Stopped};
        loop {
            let from = self.cut();
            if staging.debug.take_pause() {
                return Err(stopped(from, target));
            }
            let horizon = staging.debug.horizon(self, target);
            let mut reason = if staging.debug.cpu_armed() {
                staging.debug.exec.stopping = true;
                staging.debug.anchor_faults(self);
                let outcome = self.run_sms_stoppable(
                    &mut staging.debug.exec,
                    horizon,
                    &mut staging.recovery,
                    &mut staging.ceiling,
                    &mut staging.output,
                    video,
                    audio,
                );
                let mut reason = stopped(self.cut(), target);
                match outcome {
                    Reached(_) => {}
                    Stopped { stops, .. } => staging.debug.project(self, stops, &mut reason),
                    top_core::RunOutcome::UnknownHardware { cut, evidence } => {
                        return Err(unknown_hardware(cut, target, evidence));
                    }
                    _ => return Err(reason),
                }
                reason
            } else {
                let outcome = self.run_with_sms_output(
                    &mut Play,
                    horizon,
                    &mut staging.recovery,
                    &mut staging.output,
                    video,
                    audio,
                );
                match outcome {
                    Reached(_) => stopped(self.cut(), target),
                    top_core::RunOutcome::UnknownHardware { cut, evidence } => {
                        return Err(unknown_hardware(cut, target, evidence));
                    }
                    _ => return Err(stopped(self.cut(), target)),
                }
            };
            staging.opening = staging.opening.or(staging.output.first());
            staging.debug.timing_stops(self, from, &mut reason);
            if !reason.stops.is_empty()
                || (reason.cut == target && staging.debug.take_field_pause())
            {
                return Err(reason);
            }
            if self.cut() == target {
                return Ok(());
            }
        }
    }
}

fn unknown_hardware(cut: Time, target: Time, evidence: &'static str) -> StopReason {
    let (source, code) = if evidence == top_core::sms::SC_BUS_READ_EVIDENCE {
        (av::SourceId::ScIoBus, top_core::HackId::ScBusRead as u32)
    } else {
        (av::SourceId::DiscreteTiVdp, 0)
    };
    StopReason {
        device_errors: vec![top_host_api::DeviceFault {
            source: top_host_api::SourceId(source as u32),
            code,
            diagnostics: vec![top_host_api::Diagnostic::Evidence(evidence)],
        }],
        ..stopped(cut, target)
    }
}

pub(crate) fn speaker_level(system: &System<Sms>) -> Option<Level> {
    system.sms_board().is_gg().then(|| Level::GameGearSpeaker {
        milli: system.sms_psg_mono_level(),
    })
}

pub(crate) const PCM_RATE: Ratio = Ratio {
    numerator: SAMPLE_RATE as u64,
    denominator: NonZeroU64::MIN,
};

impl SmsSession {
    fn live_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        if crate::settings::SMS_PORT_KEYS.contains(&key) {
            return crate::settings::apply_port_option(
                self,
                crate::settings::sms_port_choice(key, value),
            );
        }
        let accepted = match key {
            crate::SMS_APERTURE_KEY if !self.board().is_gg() => {
                self.settings.overscan = match value {
                    "overscan" => true,
                    "active" => false,
                    _ => return Err(EventError::Unsupported),
                };
                true
            }
            SMS_SWAP_EYES_KEY => self.settings.set_swap_eyes(value),
            SMS_3D_KEY => self.settings.set_3d(value),
            SMS_GLASSES_KEY => self.settings.set_glasses(value),
            SMS_ANAGLYPH_COLOUR_KEY => self.settings.set_anaglyph_colour(value),
            _ => false,
        };
        if !accepted {
            return Err(EventError::Unsupported);
        }
        if self.settings.anaglyph().is_none() {
            self.staging.eyes.clear();
        }
        Ok(())
    }

    /// Wrap a loaded Master System or Game Gear machine.
    #[must_use]
    pub fn from_sms_system(system: System<Sms>) -> Self {
        let settings = SmsSettings::new(system.sms_board())
            .with_enhanced_psg(system.sms_session_identity().enhanced_psg.is_some());
        Self::configured_sms(system, settings)
    }

    /// Resolved machine configuration for movie or netplay compatibility.
    #[must_use]
    pub fn session_identity(&self) -> top_core::sms::SmsSessionIdentity {
        self.system.sms_session_identity()
    }

    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.system.sms_content_hash()
    }

    pub(crate) fn configured_sms(system: System<Sms>, mut settings: SmsSettings) -> Self {
        if let Some(discrete) = system.sms_session_identity().discrete {
            settings.sync_discrete_hacks(discrete.hacks);
        }
        if system.sms_bios_hash().is_some() {
            settings.set_firmware_boot();
        }
        let board = system.sms_board();
        let gg = board.is_gg();
        let lines = board.lines_per_field();
        let family = match board {
            crate::SmsBoard::Sg1000Ntsc | crate::SmsBoard::Sg1000IiNtsc => "sg",
            crate::SmsBoard::Sc3000Ntsc | crate::SmsBoard::Sc3000Pal => "sc",
            _ if gg => "gg",
            _ => "sms",
        };
        let aspect = if gg { (10, 9) } else { (4, 3) };
        let mut surface = Surface::new(
            NonZeroU16::new(LINE_TICKS).unwrap(),
            NonZeroU16::new(lines).unwrap(),
            Ratio {
                numerator: aspect.0,
                denominator: NonZeroU64::new(aspect.1).unwrap(),
            },
        );
        let width = if board.is_discrete_ti() {
            system
                .sms_video_aperture()
                .expect("fixed TI aperture")
                .width
        } else {
            SOURCE_WIDTH
        };
        let period = board.dot_period() as usize;
        surface.set_native_aperture(period, period * usize::from(width));
        surface.start_grid(period);
        if settings.overscan {
            if let Some(active) = system.sms_video_aperture() {
                surface.set_sms_border(active.height, board.is_pal());
            }
        } else {
            surface.set_sms_aperture(system.sms_video_aperture().unwrap_or(VideoAperture {
                // Keep LCD geometry if wrapped in 240-line mode.
                x: 48,
                y: 24,
                width: 160,
                height: 144,
            }));
        }
        let staging = Box::new(system.staging(()));
        let mut session = Self {
            system,
            staging,
            capture: Capture::with_capacity(
                usize::from(lines),
                usize::from(lines),
                usize::from(lines) * usize::from(width),
            ),
            surface,
            palette: None,
            profile: if board.is_discrete_ti() {
                crate::video::TI_COMPOSITE
            } else if gg {
                crate::video::GG_RGB444
            } else {
                crate::video::SMS_RGB222
            },
            crop_active: true,
            settings,
            info: CoreInfo {
                name: "TopEmu".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec![family.into()],
                content_types: vec![family.into()],
            },
            caps: SessionCaps {
                timestamped_input: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            integrity_gate: crate::IntegrityGate::default(),
            next_index: 0,
            field_info: None,
            digests: None,
            cheats: top_cheats::Patches::new(),
            port_movie: None,
        };
        for port in 0..2 {
            if let Some(input) = session.settings.device(port).and_then(initial_peripheral) {
                session
                    .peripheral_sample(port, session.cut(), input)
                    .expect("a new SMS session can attach its configured peripherals");
            }
        }
        session
    }

    #[must_use]
    pub fn port_device(&self, port: u32) -> Option<u32> {
        use top_core::sms::SmsDevice;
        if port == SG_TABLET_PORT {
            return self.staging.tablet_port.as_ref().map(|device| device.id);
        }
        let port = match port {
            0 => SmsPort::One,
            1 if !self.board().is_gg() => SmsPort::Two,
            _ => return None,
        };
        Some(match self.system.sms_port_device(port) {
            SmsDevice::Pad => 1,
            SmsDevice::LightPhaser => SMS_PHASER,
            SmsDevice::Paddle => SMS_PADDLE,
            SmsDevice::SportsPad => SMS_SPORTS_PAD,
        })
    }

    pub(crate) fn sync_port_settings(&mut self) {
        for port in 0..2 {
            if let Some(device) = self.port_device(port) {
                let _ = self.settings.set_device(port, device);
            }
        }
    }

    #[must_use]
    pub fn shutter_eye(&self) -> Option<ShutterEye> {
        self.system.sms_shutter_eye()
    }

    #[must_use]
    pub fn gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        if self.board().is_discrete_ti() {
            return None;
        }
        let area = self
            .system
            .sms_video_aperture()
            .filter(|_| !self.board().is_gg())?;
        Some(
            self.surface
                .gun_geometry(&(0..area.width * DOT_PERIOD, area.height), area.width),
        )
    }

    fn peripheral_sample(
        &mut self,
        port: u32,
        at: Time,
        input: SmsPortInput,
    ) -> Result<(), EventError> {
        let port = match port {
            0 => SmsPort::One,
            1 => SmsPort::Two,
            _ => return Err(EventError::Unsupported),
        };
        self.system
            .submit_input(at, SmsInput::Peripheral { port, input })
            .map_err(event_error)
    }

    #[must_use]
    pub fn board(&self) -> crate::SmsBoard {
        self.system.sms_board()
    }

    #[must_use]
    #[allow(clippy::missing_panics_doc)] // The board rates are nonzero constants.
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.board().ticks_per_second()).unwrap()
    }

    /// Queue a physical SC matrix contact change in machine time.
    ///
    /// # Errors
    /// Refuses other boards, invalid times, or a full input queue.
    pub fn submit_sc_contact(
        &mut self,
        at: Time,
        contact: ScContact,
        pressed: bool,
    ) -> Result<(), EventError> {
        self.system
            .submit_input(at, SmsInput::ScContact { contact, pressed })
            .map_err(event_error)
    }

    /// Queue the independent SC RESET key, which drives the Z80 NMI pin.
    ///
    /// # Errors
    /// Refuses other boards, invalid times, or a full input queue.
    pub fn submit_sc_reset(&mut self, at: Time, pressed: bool) -> Result<(), EventError> {
        if !self.board().is_sc() {
            return Err(EventError::Unsupported);
        }
        self.system
            .submit_input(at, SmsInput::Reset(pressed))
            .map_err(event_error)
    }

    #[must_use]
    pub fn fired_video_hacks(&self) -> u32 {
        self.system.sms_fired_hacks().bits()
    }
}

impl CoreSession for SmsSession {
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
        let board = self.board();
        let gg = board.is_gg();
        // Express PAL SC in video inputs, PAL SMS in master clocks, and
        // retain the established T-state representation on NTSC.
        let divisor = if board.is_sc() && board.is_pal() {
            u64::from(board.dot_period() / 2)
        } else if board.is_pal() {
            3
        } else {
            45
        };
        AvInfo {
            width: self.surface.width(),
            height: self.surface.height(),
            max_width: if gg {
                160
            } else if board.is_discrete_ti() {
                self.surface.width()
            } else {
                256
            },
            max_height: if gg {
                144
            } else if board.is_discrete_ti() {
                self.surface.height()
            } else {
                self.surface.height().max(240)
            },
            aspect: self.surface.aspect(),
            fps: Ratio {
                numerator: board.ticks_per_second() / divisor,
                denominator: NonZeroU64::new(board.field_ticks() / divisor).unwrap(),
            },
            sample_rate: PCM_RATE,
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        &mut self.settings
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
        Some(self.staging.speaker.as_slice())
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        // `Keys` runs its own `admit_keys` checks (ADR-0067 N2).
        if let HostEventKind::Keys { path, down } = ev.kind {
            return self.sc_keys_event(ev.at, path, down);
        }
        let at = ev.at.unwrap_or_else(|| self.cut());
        if at.domain != self.cut().domain {
            return Err(EventError::Unsupported);
        }
        if at.edge < self.cut().edge {
            return Err(EventError::Past);
        }
        match ev.kind {
            HostEventKind::Pad { port, buttons } => {
                let held = pad_bits(buttons);
                let input = match port {
                    0 if self.board().has_reset_button() => SmsInput::PadAWithReset {
                        held,
                        pause: buttons & (1 << 3) != 0,
                        reset: buttons & (1 << 2) != 0,
                    },
                    0 if self.board().is_sc() => SmsInput::PadA(held),
                    0 => SmsInput::PadAWithConsole {
                        held,
                        pressed: buttons & (1 << 3) != 0,
                    },
                    1 if !self.system.sms_board().is_gg() => SmsInput::PadB(held),
                    _ => return Err(EventError::Unsupported),
                };
                self.system.submit_input(at, input).map_err(event_error)
            }
            HostEventKind::ScKeyboard { rows, reset }
                if self.board().is_sc()
                    && at == self.cut()
                    && self
                        .system
                        .predict_field()
                        .is_some_and(|(_, field)| field.complete) =>
            {
                self.system
                    .sample_sc_keyboard(rows, reset)
                    .map_err(event_error)
            }
            HostEventKind::Gun {
                port: SG_TABLET_PORT,
                secondary: false,
                input,
            } if at == self.cut() && self.port_device(SG_TABLET_PORT).is_some() => {
                let pen = if input.offscreen {
                    Pen::AWAY
                } else {
                    Pen::at_pixel(input.x, input.y, input.buttons & 1 != 0)
                };
                self.system.sample_sg_pen(pen).map_err(event_error)
            }
            HostEventKind::Gun {
                port,
                secondary: false,
                input,
            } if !self.board().is_gg() && !self.board().is_discrete_ti() => {
                self.pointer_sample(port, at, input)
            }
            HostEventKind::Paddle {
                port,
                position,
                fire,
            } if self.port_device(port) == Some(SMS_PADDLE) => {
                self.peripheral_sample(port, at, SmsPortInput::Paddle { position, fire })
            }
            HostEventKind::Trackball { port, input }
                if self.port_device(port) == Some(SMS_SPORTS_PAD) =>
            {
                self.peripheral_sample(
                    port,
                    at,
                    SmsPortInput::SportsPad {
                        delta: input.delta.map(|v| {
                            i8::try_from(v).unwrap_or(if v < 0 { i8::MIN } else { i8::MAX })
                        }),
                        buttons: input.buttons,
                    },
                )
            }
            HostEventKind::Option { key, value } if at == self.cut() => {
                self.live_option(&key, &value)
            }
            HostEventKind::Reset(ResetKind::Soft) if at == self.cut() => {
                self.system
                    .submit_input(at, SmsInput::WarmReset)
                    .map_err(event_error)?;
                self.staging.eyes.clear();
                self.sms_discard_output();
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.apply_cheats_at_cut();
        self.run_sms_field(ctl, out, |system, target, staging, video, audio| {
            system.play(target, staging, video, audio)
        })
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.sms_save_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.sms_load_bytes(ctx, src)
    }

    fn release_state(&mut self, _: StateToken) {}
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport {
            options: self
                .settings
                .schema()
                .iter()
                .map(|def| {
                    (
                        def.key.clone(),
                        self.settings.value(&def.key).unwrap_or(&def.default).into(),
                    )
                })
                .collect(),
            enhancements: if self.outside_writes() == 0 && !self.settings.enhanced_psg() {
                vec![]
            } else {
                vec![top_host_api::EnhancementClass::MachineAltering]
            },
            hacks: self
                .session_identity()
                .discrete
                .map_or_else(alloc::vec::Vec::new, |identity| {
                    crate::fired_video_hack_titles(identity.hacks.bits())
                        .map(|(id, _)| id.into())
                        .collect()
                }),
        }
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        (!self.integrity_mode() && !self.board().is_discrete_ti()).then_some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl PortSet for SmsSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == SG_TABLET_PORT {
            return self.staging.tablet_port.as_slice();
        }
        self.settings.devices(port)
    }

    fn device(&self, port: u32) -> Option<u32> {
        self.port_device(port)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        // The cartridge fixes the device. It cannot be hot-swapped.
        if port == SG_TABLET_PORT {
            return if self.port_device(port) == Some(device) {
                Ok(())
            } else {
                Err(ControlError::Unsupported)
            };
        }
        if self.port_device(port) == Some(device) {
            return self.settings.set_device(port, device);
        }
        if !self.devices(port).iter().any(|entry| entry.id == device) {
            return Err(ControlError::Unsupported);
        }
        let input = initial_peripheral(device).unwrap_or(SmsPortInput::Pad);
        self.peripheral_sample(port, self.cut(), input)
            .map_err(|error| match error {
                EventError::Full => ControlError::Refused,
                _ => ControlError::Unsupported,
            })?;
        self.settings.set_device(port, device)?;
        self.record_port_change(port, device);
        Ok(())
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        (path == DevicePath::port(SG_TABLET_PORT) && self.port_device(path.port).is_some())
            .then_some(&SG_TABLET)
    }

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        (self.board().is_sc() && path == DevicePath::CONSOLE).then_some(&SC_KEYBOARD)
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        self.keys(path)?;
        let (rows, reset) = self.system.sc_keyboard_state()?;
        let mut set = KeySet::EMPTY;
        for (row, wired) in ScContact::WIRED.into_iter().enumerate() {
            let held = rows[row] & wired;
            for bit in 0..12 {
                if held & (1 << bit) != 0 {
                    set = set.with(u8::try_from(row).expect("seven rows") * 16 + bit);
                }
            }
        }
        if reset {
            set = set.with(SC_RESET);
        }
        Some(set)
    }
}

impl SmsSession {
    fn sc_keys_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        down: KeySet,
    ) -> Result<(), EventError> {
        admit_keys(&*self, self.cut(), at, path, &down)?;
        if !self
            .system
            .predict_field()
            .is_some_and(|(_, field)| field.complete)
        {
            return Err(EventError::Refused);
        }
        let mut rows = [0u16; 7];
        for (row, wired) in ScContact::WIRED.into_iter().enumerate() {
            for bit in 0..12 {
                if wired & (1 << bit) != 0
                    && down.contains(u8::try_from(row).expect("seven rows") * 16 + bit)
                {
                    rows[row] |= 1 << bit;
                }
            }
        }
        let reset = down.contains(SC_RESET);
        self.system
            .sample_sc_keyboard(rows, reset)
            .map_err(event_error)
    }
    fn pointer_sample(
        &mut self,
        port: u32,
        at: Time,
        input: top_host_api::GunInput,
    ) -> Result<(), EventError> {
        match self.port_device(port) {
            Some(SMS_PHASER) => {
                let aim = (!input.offscreen)
                    .then(|| Some((u8::try_from(input.x).ok()?, u8::try_from(input.y).ok()?)))
                    .flatten();
                self.peripheral_sample(
                    port,
                    at,
                    SmsPortInput::LightPhaser {
                        aim,
                        trigger: input.buttons & 1 != 0,
                    },
                )
            }
            Some(SMS_PADDLE) => {
                let socket = if port == 0 {
                    SmsPort::One
                } else {
                    SmsPort::Two
                };
                let position = if input.offscreen {
                    self.system.sms_paddle_position(socket)
                } else {
                    u8::try_from(input.x).unwrap_or(u8::MAX)
                };
                self.peripheral_sample(
                    port,
                    at,
                    SmsPortInput::Paddle {
                        position,
                        fire: input.buttons & 1 != 0,
                    },
                )
            }
            _ => Ok(()), // Desktop shares one pointer between both SMS ports.
        }
    }

    #[allow(clippy::too_many_lines)] // Retain capture, presentation and effects at one field cut.
    fn run_sms_field<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
        play: impl FnOnce(
            &mut System<Sms>,
            Time,
            &mut SmsStaging,
            &mut crate::palette::Writer<'_, '_>,
            &mut crate::Pcm,
        ) -> Result<(), StopReason>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        self.digests = None;
        self.field_info = None;
        self.staging.rewound = None;
        let partial = self.staging.partial.take();
        if partial.is_none() {
            self.staging.opening = None;
        }
        let Some((target, interval)) = partial
            .map(|(interval, _)| (Time::md(interval.end), interval))
            .or_else(|| self.system.predict_field())
        else {
            return RunOutcome::Stopped(stopped(self.cut(), self.cut()));
        };
        let (mut video, pcm, projected) = self.capture.start(
            self.system.audio_position(),
            partial.map(|(_, prefix)| prefix),
            None,
        );
        let outcome = play(&mut self.system, target, &mut self.staging, &mut video, pcm);
        self.staging.speaker = speaker_level(&self.system);
        let mut stop = outcome.err();
        if let Some(reason) = &mut stop {
            if reason.cut != target {
                self.staging.partial = Some((interval, video.prefix()));
                return RunOutcome::Stopped(stop.unwrap());
            }
            reason.field_finalized = true;
        }

        pcm.complete &= self.system.audio_position() == pcm.first + pcm.frames.len() as u64;
        let mut metadata = self.system.field_info(
            interval.start / self.system.sms_board().field_ticks(),
            interval,
        );
        metadata.complete &= pcm.complete;
        let mut field = video.finish(metadata);
        let board = self.system.sms_board();
        field.source = if board.is_discrete_ti() {
            av::SourceId::DiscreteTiVdp
        } else if board.is_gg() {
            av::SourceId::GameGear
        } else {
            av::SourceId::MasterSystem
        };
        let info = crate::project(&field, projected);
        if field.info.complete {
            self.digests = field
                .digest()
                .zip(pcm.digest())
                .map(|(vid2, aud1)| crate::FrameDigests { vid2, aud1 });
        }
        let aperture = self.system.sms_video_aperture();
        if let Some(aperture) = aperture {
            if self.settings.overscan {
                self.surface
                    .set_sms_border(aperture.height, self.system.sms_board().is_pal());
            } else {
                self.surface.set_sms_aperture(aperture);
            }
        }
        let eye = self.system.sms_picture_eye();
        let history = ctl.phase != top_host_api::ExecutionPhase::Speculative;
        let stereo = eye
            .zip(self.settings.anaglyph())
            .filter(|_| history && info.complete);
        let monocular = eye.filter(|_| history && info.complete && self.settings.monocular());
        if history && (eye.is_none() || aperture.is_none()) {
            self.staging.eyes.forget_pair();
        }
        let chosen = self.settings.shows_eye(eye);
        if (ctl.video || stereo.is_some() || monocular.is_some())
            && (chosen || !self.staging.eyes.can_repeat(info.index))
            && let Some(aperture) = aperture
        {
            self.surface.clear();
            // The first recorded dot of an externally loaded suffix can
            // begin inside a row. Leave preceding pixels at their cleared
            // values while keeping the observed suffix at its physical X.
            let mut display_info = info;
            if !interval.complete
                && let Some((raster, x, at)) = self.staging.opening
            {
                display_info.start = Time::md(at);
                display_info.start_cut = Some(av::FieldCut {
                    raster,
                    offset: u64::from(x) * u64::from(board.dot_period()),
                    line_ticks: u64::from(if board.is_discrete_ti() {
                        aperture.width
                    } else {
                        SOURCE_WIDTH
                    }) * u64::from(board.dot_period()),
                });
            }
            self.surface.resolve(
                &top_host_api::Field {
                    info: display_info,
                    lines: projected,
                    spans: field.spans,
                    codes: field.codes,
                    select: &[],
                },
                self.profile,
            );
            if let Some((eye, mode)) = stereo {
                self.staging.eyes.present(
                    &mut self.surface,
                    info.index,
                    eye,
                    mode,
                    self.settings.anaglyph_colour,
                    self.settings.eye_order,
                );
            } else if let Some(eye) = monocular {
                self.staging
                    .eyes
                    .present_monocular(&mut self.surface, info.index, eye);
            }
            if ctl.video {
                if chosen {
                    self.staging.eyes.note_shown(info.index);
                }
                out.video = VideoOut::Software(self.surface.frame(self.field_info.insert(info)));
            }
        } else if ctl.video && aperture.is_none() && !self.staging.eyes.has_shown() {
            // The LCD has no known picture here (U-0402) and the host holds
            // none of this timeline. Blank its screen once. This says nothing
            // about what the LCD shows.
            self.surface.clear();
            self.staging.eyes.note_shown(info.index);
            out.video = VideoOut::Software(self.surface.frame(self.field_info.insert(info)));
        } else if ctl.video {
            // The one-eye view leaves this field out, or the LCD has no known
            // picture. The host holds a picture of this timeline.
            out.video = VideoOut::Duplicate;
        }
        if ctl.audio && pcm.complete && !pcm.frames.is_empty() {
            out.audio.push(PcmBatch {
                first: pcm.first,
                rate: PCM_RATE,
                frames: &pcm.frames,
            });
        }
        if ctl.phase == top_host_api::ExecutionPhase::Retained {
            self.staging.saves.confirm(self.system.sms_save_bytes());
            if !self.system.sms_board().is_discrete_ti()
                && self.staging.debug.reapply_locks(&mut self.system)
            {
                out.effects.stage(palette_retry_notice(self.system.cut()));
            }
        }
        stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }
}

fn palette_retry_notice(time: Time) -> top_host_api::Effect {
    use top_host_api::{Effect, EffectKind, Message, MessageLevel, MessageTarget, MessageType};

    Effect {
        time,
        source: crate::VDP,
        ordinal: 0,
        kind: EffectKind::Message(Message {
            text: "Some palette locks could not be reapplied. The emulator will retry on the next frame.".into(),
            duration_ms: 3_000,
            priority: 1,
            level: MessageLevel::Warn,
            target: MessageTarget::Osd,
            kind: MessageType::Notification,
            progress: -1,
        }),
    }
}

fn initial_peripheral(device: u32) -> Option<SmsPortInput> {
    match device {
        SMS_PHASER => Some(SmsPortInput::LightPhaser {
            aim: None,
            trigger: false,
        }),
        SMS_PADDLE => Some(SmsPortInput::Paddle {
            position: 128,
            fire: false,
        }),
        SMS_SPORTS_PAD => Some(SmsPortInput::SportsPad {
            delta: [0; 2],
            buttons: 0,
        }),
        _ => None,
    }
}

pub(crate) fn pad_bits(mask: u16) -> u16 {
    // RetroPad B and A are the two action buttons. Directions are contiguous.
    ((mask >> 4) & 0x0f) | ((mask & 1) << 4) | ((mask & (1 << 8)) >> 3)
}

#[cfg(test)]
mod tests {
    mod anaglyph;
    mod guest_faults;
    mod rewind;

    use alloc::{boxed::Box, vec::Vec};
    use top_core::cartridge::sms::{Board, SegaWiring, SramSize};
    use top_core::sms::{FIELD_TICKS, LINES_PER_FIELD, TICK_RATE};
    use top_host_api::{Effect, EffectSink, ExecutionPhase};

    use super::*;
    use crate::{SmsBatterySave, WriteAck};

    const SMS: crate::SmsBoard = crate::SmsBoard::Sms2ExportNtsc;
    const GG: crate::SmsBoard = crate::SmsBoard::GameGear3155378Ntsc;
    const PAL1: crate::SmsBoard = crate::SmsBoard::Sms1ExportPal;
    const PAL2: crate::SmsBoard = crate::SmsBoard::Sms2ExportPal;
    // Unmute PSG tone 0, select left on GG, then halt.
    const TONE: &[u8] = &[0x3e, 0x90, 0xd3, 0x7f, 0x3e, 0x10, 0xd3, 0x06, 0x76];

    #[derive(Debug, Default, PartialEq, Eq)]
    struct Pcm(Vec<(u64, [i16; 2])>);
    impl top_host_api::AudioSink for Pcm {
        fn push(&mut self, batch: PcmBatch<'_>) {
            assert_eq!(batch.rate, PCM_RATE);
            self.0
                .extend((batch.first..).zip(batch.frames.iter().copied()));
        }
    }

    struct Effects;
    impl EffectSink for Effects {
        fn stage(&mut self, _: Effect) {
            panic!("unexpected effect");
        }
    }

    #[derive(Default)]
    struct Bytes(Vec<u8>);
    impl StateSink for Bytes {
        fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }

    fn boot(board: crate::SmsBoard, program: &[u8], instance: u64) -> SmsSession {
        SmsSettings::new(board)
            .load(
                program.into(),
                None,
                None,
                NonZeroU64::new(instance).unwrap(),
            )
            .unwrap()
    }

    #[test]
    fn discrete_settings_select_hypotheses_and_attribute_strict_sc_stop() {
        use top_core::HackId;
        let sc = crate::SmsBoard::Sc3000Ntsc;
        let settings = SmsSettings::new(sc);
        assert_eq!(settings.value("HACK-0016"), None);
        assert_eq!(settings.value("HACK-0017"), Some("on"));
        assert_eq!(SmsSettings::new(SMS).value("HACK-0017"), None);
        assert_eq!(
            SmsSettings::new(crate::SmsBoard::Sg1000Ntsc).value("HACK-0017"),
            None
        );

        let mut strict = settings
            .with_discrete_hack(HackId::ScBusRead, false)
            .load([0xdb, 0xe0, 0x76].into(), None, None, NonZeroU64::MIN)
            .unwrap();
        assert_eq!(strict.options().value("HACK-0017"), Some("off"));
        assert!(strict.integrity().hacks.is_empty());
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Pcm::default(),
            effects: &mut Effects,
        };
        let RunOutcome::Stopped(reason) = strict.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ) else {
            panic!("strict SC did not stop");
        };
        assert_eq!(
            reason.device_errors,
            [top_host_api::DeviceFault {
                source: top_host_api::SourceId(av::SourceId::ScIoBus as u32),
                code: HackId::ScBusRead as u32,
                diagnostics: vec![top_host_api::Diagnostic::Evidence(
                    top_core::sms::SC_BUS_READ_EVIDENCE
                )],
            }]
        );
    }

    #[test]
    fn directly_constructed_sc_resolves_ti_lines_and_never_offers_volatile_save() {
        let mut rom = vec![0; 0x8000];
        let program = [
            0x3e, 7, 0xd3, 0xbf, 0x3e, 0x87, 0xd3, 0xbf, // TI cyan backdrop
            0x3e, 0x40, 0x32, 0x00, 0x80, // volatile expansion RAM
            0xdb, 0xe0, 0x76, // float under HACK-0017, then HALT
        ];
        rom[..program.len()].copy_from_slice(&program);
        let machine = System::sms_boot_cartridge(
            crate::SmsBoard::Sc3000Ntsc,
            rom.into_boxed_slice(),
            Some(Board::sg(top_core::cartridge::sms::SgWiring::BasicIIB)),
            None,
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut session = SmsSession::from_sms_system(machine);
        assert!(session.battery_save_filename().is_none());
        let mut pcm = Pcm::default();
        let mut effects = Effects;
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut pcm,
            effects: &mut effects,
        };
        assert!(matches!(
            session.run_frame(
                RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained
                },
                &mut out,
            ),
            RunOutcome::FrameDone
        ));
        let VideoOut::Software(frame) = out.video else {
            panic!("expected TI frame")
        };
        assert_eq!((frame.width, frame.height), (284, 192));
        let row = frame.pitch as usize;
        assert_eq!(&frame.pixels[row..row + 4], &0x0033_dde6u32.to_ne_bytes());
        assert_eq!(session.system.sms_cart_ram()[0], 0x40);
        assert!(session.save_write().is_none());
        assert_eq!(session.integrity().hacks, ["HACK-0017"]);
        assert_eq!(session.fired_video_hacks(), 1 << 16);
    }

    #[test]
    fn pal_sc_session_reports_exact_av_and_keeps_the_native_dot_grid() {
        let board = crate::SmsBoard::Sc3000Pal;
        let mut session = boot(
            board,
            &[
                0x3e, 7, 0xd3, 0xbf, 0x3e, 0x87, 0xd3, 0xbf, // TI backdrop
                0x3e, 0x82, 0xd3, 0x7f, 0x3e, 0, 0xd3, 0x7f, 0x3e, 0x90, 0xd3, 0x7f, 0x76,
            ],
            1,
        );
        let av_info = session.av_info();
        assert_eq!(session.ticks_per_second().get(), 7_688_862_660_000);
        assert_eq!((av_info.width, av_info.height), (284, 192));
        assert_eq!(av_info.fps.numerator, 10_738_635);
        assert_eq!(av_info.fps.denominator.get(), 684 * 313);
        assert_eq!(av_info.sample_rate, PCM_RATE);
        let mut pcm = Pcm::default();
        let mut effects = Effects;
        for field in 1..=4 {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut pcm,
                effects: &mut effects,
            };
            assert!(matches!(
                session.run_frame(
                    RunControl {
                        video: true,
                        audio: true,
                        audio_never_needed: false,
                        phase: ExecutionPhase::Retained,
                    },
                    &mut out
                ),
                RunOutcome::FrameDone
            ));
            let VideoOut::Software(frame) = out.video else {
                panic!("expected TI frame");
            };
            assert_eq!((frame.width, frame.height), (284, 192));
            let row = frame.pitch as usize;
            assert_eq!(&frame.pixels[row..row + 4], &0x0033_dde6u32.to_ne_bytes());
            assert_eq!(session.cut().edge, field * 1_432_000 * 342 * 313);
            assert!(session.digests().is_some());
        }
        assert_eq!(
            pcm.0.len() as u64,
            (4 * 684 * 313 * 48_000u64).div_ceil(10_738_635)
        );
        assert!(pcm.0.iter().any(|(_, frame)| *frame != [0; 2]));

        let cut = Time::md(session.cut().edge + 10 * u64::from(board.dot_period()) + 1);
        assert!(matches!(
            session.system.run_until(&mut Play, cut, &mut session.staging.recovery),
            top_core::RunOutcome::Reached(at) if at == cut
        ));
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut pcm,
            effects: &mut effects,
        };
        assert!(matches!(
            session.run_frame(
                RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut out
            ),
            RunOutcome::FrameDone
        ));
        let VideoOut::Software(frame) = out.video else {
            panic!("expected partial TI frame");
        };
        assert_eq!((frame.width, frame.height), (284, 192));
        assert_eq!(&frame.pixels[..44], &[0; 44]);
        assert_eq!(&frame.pixels[44..48], &0x0033_dde6u32.to_ne_bytes());
        assert!(session.digests().is_none());
    }

    #[test]
    fn segascope_options_change_only_video_and_always_give_a_picture() {
        // The program stays on the right eye. The host holds no picture of the
        // left eye after a change, so a left view shows the field it has.
        let mut session = boot(SMS, &[0x3e, 0, 0x32, 0xf8, 0xff, 0x76], 1);
        let fields = [
            Some((SMS_3D_KEY, "left")),
            None,
            Some((SMS_GLASSES_KEY, "on")),
            Some((SMS_3D_KEY, "right")),
            Some((SMS_3D_KEY, "both")),
            Some((SMS_3D_KEY, "left")),
            Some((SMS_GLASSES_KEY, "off")),
        ];
        for (index, option) in (1_u64..).zip(fields) {
            if let Some((key, value)) = option {
                session
                    .push_event(HostEvent {
                        at: None,
                        kind: HostEventKind::Option {
                            key: key.into(),
                            value: value.into(),
                        },
                    })
                    .unwrap();
            }
            let mut pcm = Pcm::default();
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut pcm,
                effects: &mut Effects,
            };
            let ctl = RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            };
            assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
            assert!(matches!(out.video, VideoOut::Software(_)), "field {index}");
            assert!(!pcm.0.is_empty());
            assert_eq!(session.shutter_eye(), Some(ShutterEye::Right));
            assert_eq!(session.cut().edge, index * FIELD_TICKS);
        }
    }

    fn capture(session: &mut SmsSession, phase: ExecutionPhase) -> Pcm {
        let mut pcm = Pcm::default();
        let mut outputs = FrameOutputs {
            video: VideoOut::None,
            audio: &mut pcm,
            effects: &mut Effects,
        };
        let ctl = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase,
        };
        assert_eq!(session.run_frame(ctl, &mut outputs), RunOutcome::FrameDone);
        pcm
    }

    fn bytes(session: &mut SmsSession, ctx: StateContext) -> Vec<u8> {
        let mut bytes = Bytes::default();
        assert_eq!(
            session.save_state(ctx, &mut bytes).unwrap(),
            StateToken::Unmanaged
        );
        bytes.0
    }

    fn pad(session: &mut SmsSession, at: u64, port: u32, buttons: u16) -> Result<(), EventError> {
        session.push_event(HostEvent {
            at: Some(Time::md(at)),
            kind: HostEventKind::Pad { port, buttons },
        })
    }

    #[test]
    fn portable_state_loads_sms_v2_with_pending_pad_input() {
        // Written by 5c3dff01 using the synthetic HALT program and the
        // pending pad event below, at the power-on cut with zeroed RAM.
        let fixture = include_bytes!("../tests/fixtures/sms-file-v2.topstate");
        let mut expected = boot(SMS, &[0x76], 1);
        pad(&mut expected, 1000, 0, 1).unwrap();
        let mut restored = boot(SMS, &[0x76], 2);
        restored
            .load_state(StateContext::File, StateSource::Bytes(fixture))
            .unwrap();
        assert_eq!(
            bytes(&mut restored, StateContext::SameBinary),
            bytes(&mut expected, StateContext::SameBinary)
        );
        assert_eq!(
            capture(&mut restored, ExecutionPhase::Retained),
            capture(&mut expected, ExecutionPhase::Retained)
        );
        assert_eq!(
            bytes(&mut restored, StateContext::File),
            bytes(&mut expected, StateContext::File)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One trace compares all successive cuts to an unarmed run.
    fn native_debugger_watchpoints_preserve_the_exclusive_cut_and_field() {
        use top_host_api::{
            AccessKind, AccessPhase, AccessSpace, Rule, RuleSelector, StepUnit, StopDetail,
        };
        let program = [
            0x3e, 0x99, // LD A,$99
            0x32, 0x00, 0xc0, // LD ($C000),A
            0xd3, 0xbf, // OUT ($BF),A – first VDP command byte
            0xdb, 0xbf, // IN A,($BF) – clears the command phase
            0x76,
        ];
        for board in [SMS, GG] {
            let mut session = boot(board, &program, 1);
            let mut reference = boot(board, &program, 2);
            let master = crate::Z80;
            let memory = crate::Z80_SPACE;
            let ports = session.io_space(master).unwrap();
            let breakpoint = session
                .set_rule(Rule {
                    source: master,
                    selector: RuleSelector::Instruction { pc: 0 },
                })
                .unwrap();
            let watch = |space, address, kind, phase| Rule {
                source: master,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(space),
                    addresses: address..=address,
                    kind,
                    lanes: 1,
                    action: top_host_api::RuleAction::Stop,
                    phase,
                    value: None,
                    status: None,
                },
            };
            let fetch = session
                .set_rule(watch(memory, 0, AccessKind::Execute, AccessPhase::Pre))
                .unwrap();
            let write = session
                .set_rule(watch(memory, 0xc000, AccessKind::Write, AccessPhase::Post))
                .unwrap();
            let read = session
                .set_rule(watch(memory, 1, AccessKind::Read, AccessPhase::Post))
                .unwrap();
            let out_port = session
                .set_rule(watch(ports, 0xbf, AccessKind::Write, AccessPhase::Post))
                .unwrap();
            let pre = session
                .set_rule(watch(ports, 0xbf, AccessKind::Read, AccessPhase::Pre))
                .unwrap();
            let post = session
                .set_rule(watch(ports, 0xbf, AccessKind::Read, AccessPhase::Post))
                .unwrap();
            let hash = |session: &mut SmsSession| {
                let (mut scratch, mut cache) = session.system.hash_tools();
                session.system.state_hash(&mut scratch, &mut cache).unwrap()
            };
            let initial = hash(&mut reference);
            let step_once = |session: &mut SmsSession| {
                let mut pcm = Pcm::default();
                let mut out = FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut pcm,
                    effects: &mut Effects,
                };
                let result = session.run_frame(
                    RunControl {
                        video: true,
                        audio: true,
                        audio_never_needed: false,
                        phase: ExecutionPhase::Retained,
                    },
                    &mut out,
                );
                (result, pcm)
            };
            let (RunOutcome::Stopped(zero), pcm) = step_once(&mut session) else {
                panic!("breakpoint")
            };
            assert!(pcm.0.is_empty());
            assert_eq!(zero.cut, Time::md(0));
            assert_eq!(
                zero.stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(),
                [breakpoint, fetch]
            );
            assert_eq!(hash(&mut session), initial);
            assert!(zero.stops.iter().all(|stop| stop.pending));
            // Adding a rule at the same cut preserves the first two
            // waivers, and reports only the new pending occurrence.
            let new_breakpoint = session
                .set_rule(Rule {
                    source: master,
                    selector: RuleSelector::Instruction { pc: 0 },
                })
                .unwrap();
            let (RunOutcome::Stopped(second), _) = step_once(&mut session) else {
                panic!("same-cut breakpoint")
            };
            assert_eq!(second.cut, zero.cut);
            assert_eq!(second.stops.len(), 1);
            assert_eq!(second.stops[0].rule_id, new_breakpoint);
            for (id, edge) in [
                (read, 316),
                (write, 901),
                (out_port, 1396),
                (pre, 1711),
                (post, 1891),
            ] {
                let (RunOutcome::Stopped(stop), _) = step_once(&mut session) else {
                    panic!("watchpoint {id}")
                };
                assert_eq!(stop.stops[0].rule_id, id);
                assert_eq!(stop.cut, Time::md(edge));
                reference
                    .system
                    .play(stop.cut, &mut reference.staging, &mut (), &mut ())
                    .unwrap();
                assert_eq!(hash(&mut session), hash(&mut reference));
                if id == pre {
                    assert_eq!(stop.stops[0].at, Time::md(1710));
                    let access = stop.stops[0].activity.as_ref().unwrap().access.unwrap();
                    assert_eq!(access.address, 0x99bf);
                    assert!(access.pending);
                    assert!(session.sms_vdp().unwrap().second_command_byte);
                }
                if id == post {
                    assert!(!session.sms_vdp().unwrap().second_command_byte);
                    assert!(matches!(
                        stop.stops[0].detail,
                        StopDetail::Access {
                            value: Some(_),
                            status: Some(0),
                            ..
                        }
                    ));
                }
            }
            session.step(StepUnit::Instruction { master }).unwrap();
            let (RunOutcome::Stopped(step), _) = step_once(&mut session) else {
                panic!("instruction step")
            };
            assert!(matches!(
                step.stops[0].detail,
                StopDetail::Step(StepUnit::Instruction { .. })
            ));
            let (done, pcm) = step_once(&mut session);
            assert!(matches!(done, RunOutcome::FrameDone));
            let mut straight = boot(board, &program, 3);
            let (done, expected) = step_once(&mut straight);
            assert!(matches!(done, RunOutcome::FrameDone));
            assert_eq!(pcm, expected);
            assert_eq!(session.digests(), straight.digests());
            assert_eq!(hash(&mut session), hash(&mut straight));
            let field = session.step(StepUnit::Field).unwrap();
            let (RunOutcome::Stopped(frame_end), _) = step_once(&mut session) else {
                panic!("field step")
            };
            assert!(frame_end.field_finalized);
            assert_eq!(frame_end.cut, Time::md(2 * board.field_ticks()));
            assert_eq!(frame_end.stops[0].rule_id, field);
        }
    }

    #[test]
    fn native_palette_edit_is_a_replayable_host_event_with_native_packing() {
        use crate::PaletteEdit;
        for (board, index, word, expected) in [
            (SMS, 20, 0x3a, &[0x3a][..]),
            (GG, 20, 0xc37, &[0x37, 0x0c][..]),
            (GG, 4, 0x751, &[0x51, 0x07][..]),
        ] {
            let mut session = boot(board, &[0x76], 1);
            session
                .edit_palette(PaletteEdit::Set {
                    index,
                    word,
                    locked: false,
                })
                .unwrap();
            let start = usize::from(index) * expected.len();
            assert!(
                session.sms_vdp().unwrap().cram[start..start + expected.len()]
                    .iter()
                    .all(|&b| b != expected[0])
            );
            let pending = bytes(&mut session, StateContext::File);
            let mut restored = boot(board, &[0x76], 2);
            restored
                .load_state(StateContext::File, StateSource::Bytes(&pending))
                .unwrap();
            capture(&mut session, ExecutionPhase::Retained);
            capture(&mut restored, ExecutionPhase::Retained);
            for live in [&session, &restored] {
                assert_eq!(
                    &live.sms_vdp().unwrap().cram[start..start + expected.len()],
                    expected
                );
            }
            assert_eq!(
                bytes(&mut session, StateContext::SameBinary),
                bytes(&mut restored, StateContext::SameBinary)
            );
        }
    }

    #[test]
    fn palette_locks_retry_a_full_queue_and_reset_restores_the_original() {
        use crate::PaletteEdit;
        #[derive(Default)]
        struct Notices(Vec<Effect>);
        impl EffectSink for Notices {
            fn stage(&mut self, effect: Effect) {
                self.0.push(effect);
            }
        }
        let mut session = boot(SMS, &[0x76], 1);
        let original = session.sms_vdp().unwrap().cram[0];
        let word = original ^ 1;
        session
            .edit_palette(PaletteEdit::Set {
                index: 0,
                word: u16::from(word),
                locked: true,
            })
            .unwrap();
        capture(&mut session, ExecutionPhase::Retained);
        session
            .system
            .submit_input(
                session.cut(),
                SmsInput::DebugColour {
                    index: 0,
                    word: u16::from(original),
                },
            )
            .unwrap();
        capture(&mut session, ExecutionPhase::Speculative);
        let future = session.cut().edge + FIELD_TICKS;
        while pad(&mut session, future, 0, 0).is_ok() {}
        assert_eq!(
            session.edit_palette(PaletteEdit::ResetLocks),
            Err(top_host_api::DebugError::QueueFull)
        );
        let mut notices = Notices::default();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Pcm::default(),
            effects: &mut notices,
        };
        let ctl = RunControl {
            video: false,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
        assert_eq!(notices.0, [palette_retry_notice(session.cut())]);
        assert_eq!(session.sms_vdp().unwrap().cram[0], original);
        assert_eq!(session.system.sms_input_slots_remaining(), 0);
        // The events at the next field start free slots, so the retry is
        // admitted at that field boundary and takes effect on resume.
        capture(&mut session, ExecutionPhase::Retained);
        capture(&mut session, ExecutionPhase::Retained);
        assert_eq!(session.sms_vdp().unwrap().cram[0], word);
        session.edit_palette(PaletteEdit::ResetLocks).unwrap();
        capture(&mut session, ExecutionPhase::Retained);
        assert_eq!(session.sms_vdp().unwrap().cram[0], original);
    }

    #[test]
    fn a_palette_lock_arms_the_probe_until_it_is_released() {
        use crate::PaletteEdit;
        let mut session = boot(SMS, &[0x76], 1);
        let edit = |locked| PaletteEdit::Set {
            index: 0,
            word: 3,
            locked,
        };
        assert!(!session.probe().unwrap().armed());
        // An edit that is not locked holds nothing.
        session.edit_palette(edit(false)).unwrap();
        assert!(!session.probe().unwrap().armed());

        session.edit_palette(edit(true)).unwrap();
        assert!(session.probe().unwrap().armed());
        capture(&mut session, ExecutionPhase::Retained);
        assert!(session.probe().unwrap().armed());
        session.edit_palette(PaletteEdit::ResetLocks).unwrap();
        assert!(!session.probe().unwrap().armed());
    }

    #[test]
    fn sms_palette_edits_and_locks_are_cleared_on_slot_load() {
        use crate::PaletteEdit;
        let mut session = boot(SMS, &[0x76], 1);
        let edit = |session: &mut SmsSession, word| {
            session
                .edit_palette(PaletteEdit::Set {
                    index: 0,
                    word,
                    locked: true,
                })
                .unwrap();
            capture(session, ExecutionPhase::Retained);
        };
        edit(&mut session, 3);
        let mut slot = session.new_slot();
        session.save_slot(&mut slot).unwrap();
        edit(&mut session, 7);
        session.load_slot(&mut slot).unwrap();
        capture(&mut session, ExecutionPhase::Retained);
        assert_eq!(session.sms_vdp().unwrap().cram[0], 3);
        session.edit_palette(PaletteEdit::ResetLocks).unwrap();
        capture(&mut session, ExecutionPhase::Retained);
        assert_eq!(session.sms_vdp().unwrap().cram[0], 3);
    }

    #[test]
    fn native_profiles_deliver_indexed_pcm_and_portable_geometry() {
        for board in [SMS, GG] {
            let gg = board.is_gg();
            let mut session = boot(board, TONE, 1);
            let av = session.av_info();
            let (w, h) = if gg { (160, 144) } else { (256, 192) };
            assert_eq!((av.width, av.height), (w, h));
            assert_eq!(av.sample_rate, PCM_RATE);
            assert_eq!(
                av.fps.numerator * FIELD_TICKS,
                av.fps.denominator.get() * TICK_RATE
            );
            assert_eq!(session.ports().device(1), (!gg).then_some(1));
            assert_eq!(session.probe().unwrap().cpus()[0].source, crate::Z80);
            let first = capture(&mut session, ExecutionPhase::Retained);
            let second = capture(&mut session, ExecutionPhase::Retained);
            assert_eq!(session.cut(), Time::md(2 * FIELD_TICKS));
            assert_eq!(first.0.len(), 802);
            assert!(
                first
                    .0
                    .iter()
                    .enumerate()
                    .all(|(i, (frame, _))| *frame == i as u64)
            );
            assert_eq!(second.0[0].0, 802);
            assert!(first.0.iter().any(|(_, frame)| frame[0] > 0));
            assert!(first.0.iter().skip(2).all(|(_, [left, right])| if gg {
                *right == 0
            } else {
                left == right
            }));
        }
    }

    #[test]
    fn game_gear_speaker_level_ignores_headphone_mask_and_follows_file_load() {
        // Mute the headphones before unmuting PSG tone 0.
        let program = [0x3e, 0x00, 0xd3, 0x06, 0x3e, 0x90, 0xd3, 0x7f, 0x76];
        let mut session = boot(GG, &program, 1);
        let boot_file = bytes(&mut session, StateContext::File);
        let boot_level = session.levels().unwrap()[0];
        let pcm = capture(&mut session, ExecutionPhase::Retained);
        assert!(pcm.0.iter().all(|(_, frame)| *frame == [0, 0]));
        let sounding = Level::GameGearSpeaker {
            milli: session.system.sms_psg_mono_level(),
        };
        assert_ne!(sounding, boot_level);
        assert_eq!(session.levels().unwrap(), &[sounding]);

        session
            .load_state(StateContext::File, StateSource::Bytes(&boot_file))
            .unwrap();
        assert_eq!(session.levels().unwrap(), &[boot_level]);
        assert!(boot(SMS, &program, 2).levels().unwrap().is_empty());
    }

    #[test]
    fn session_pcm_is_contiguous_across_a_mid_field_stop() {
        for board in [SMS, GG] {
            let mut reference = boot(board, TONE, 1);
            let mut session = boot(board, TONE, 2);
            let expected = capture(&mut reference, ExecutionPhase::Retained);
            let ctl = RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            };
            let stop = Time::md(FIELD_TICKS / 3);
            let mut delivered = Pcm::default();
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut delivered,
                effects: &mut Effects,
            };
            // Inject a stop after capturing a real prefix. SESSION1 has
            // no host control to arm a debugger stop on these profiles.
            let outcome =
                session.run_sms_field(ctl, &mut out, |system, target, staging, video, pcm| {
                    system.play(stop, staging, video, pcm).unwrap();
                    Err(stopped(stop, target))
                });
            assert!(matches!(outcome, RunOutcome::Stopped(_)));
            assert!(matches!(out.video, VideoOut::None));
            assert!(delivered.0.is_empty());
            assert_eq!(session.cut(), stop);
            assert!(session.staging.partial.is_some());
            assert!(!session.capture.pcm.frames.is_empty());
            assert_eq!(capture(&mut session, ctl.phase), expected);
            assert_eq!(session.digests(), reference.digests());
            assert_eq!(session.cut(), reference.cut());
            assert_eq!(
                capture(&mut session, ctl.phase),
                capture(&mut reference, ctl.phase)
            );
        }
    }

    #[test]
    fn sms_software_frame_keeps_native_pixels_and_marks_an_external_suffix() {
        // Set backdrop CRAM 16 to RGB222 red while display is disabled.
        let program = [
            0x3e, 0x10, 0xd3, 0xbf, 0x3e, 0xc0, 0xd3, 0xbf, 0x3e, 0x03, 0xd3, 0xbe, 0x76,
        ];
        let mut session = boot(SMS, &program, 1);
        let ctl = RunControl {
            video: true,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let mut audio = Pcm::default();
        let mut effects = Effects;
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
        let VideoOut::Software(frame) = out.video else {
            panic!("native software frame");
        };
        let info = frame.field.unwrap();
        assert_eq!((frame.width, frame.height, frame.pitch), (256, 192, 1024));
        assert_eq!(frame.format, top_host_api::PixelFormat::Xrgb8888);
        assert!(info.aligned && info.complete);
        assert_eq!(info.end, Time::md(FIELD_TICKS));
        assert_eq!(
            frame.aspect,
            Ratio {
                numerator: 4,
                denominator: NonZeroU64::new(3).unwrap()
            }
        );
        let red = 0x00ff_0000u32.to_ne_bytes();
        assert_eq!(&frame.pixels[1024..1028], &red);
        assert!(session.digests().is_some());

        let mut source = boot(SMS, &program, 2);
        // Load just after X=100 on row 10. The missing prefix stays black;
        // the first available red dot still lands at X=101.
        let cut = Time::md(10 * u64::from(LINE_TICKS) + 116 * u64::from(DOT_PERIOD) + 1);
        source
            .system
            .play(cut, &mut source.staging, &mut (), &mut ())
            .unwrap();
        let file = bytes(&mut source, StateContext::File);
        let mut fresh = boot(SMS, &program, 3);
        fresh
            .load_state(StateContext::File, StateSource::Bytes(&file))
            .unwrap();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        assert_eq!(fresh.run_frame(ctl, &mut out), RunOutcome::FrameDone);
        let VideoOut::Software(frame) = out.video else {
            panic!("native suffix");
        };
        assert!(!frame.field.unwrap().complete);
        let edge = 10 * 1024 + 101 * 4;
        assert!(frame.pixels[..edge].iter().all(|&byte| byte == 0));
        assert_eq!(&frame.pixels[edge..edge + 4], &red);
        assert!(fresh.digests().is_none());
    }

    #[test]
    fn game_gear_run_frame_presents_native_rgb444_through_lcd_crop() {
        let program = [
            // Set the backdrop to RGB444 0x7a3 before enabling Mode 4.
            0x3e, 0x20, 0xd3, 0xbf, 0x3e, 0xc0, 0xd3, 0xbf, 0x3e, 0xa3, 0xd3, 0xbe, 0x3e, 0x07,
            0xd3, 0xbe, // Prepare 224-line mode with display disabled.
            0x3e, 0x10, 0xd3, 0xbf, 0x3e, 0x81, 0xd3, 0xbf,
            // Wait for line 32. The 192-line crop would start above this change.
            0xdb, 0x7e, 0xfe, 0x20, 0x20, 0xfa, 0x3e, 0x06, 0xd3, 0xbf, 0x3e, 0x80, 0xd3, 0xbf,
            0x76,
        ];
        let mut session = boot(GG, &program, 1);
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Pcm::default(),
            effects: &mut Effects,
        };
        let ctl = RunControl {
            video: true,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
        let VideoOut::Software(frame) = out.video else {
            panic!("native GG software frame");
        };
        assert_eq!((frame.width, frame.height), (160, 144));
        assert!(frame.field.unwrap().complete);
        let colour = 0x0033_aa77u32.to_ne_bytes();
        for (x, y) in [(0, 0), (159, 0), (0, 143), (159, 143)] {
            let at = y * usize::try_from(frame.pitch).unwrap() + x * 4;
            assert_eq!(&frame.pixels[at..at + 4], &colour);
        }
        assert!(session.digests().is_some());
    }

    #[test]
    fn gg_lcd_crops_rgb444_at_all_four_edges() {
        let session = boot(GG, &[0x76], 1);
        let mut surface = session.surface;
        let info = top_host_api::FieldInfo {
            index: 0,
            start: Time::md(0),
            end: Time::md(FIELD_TICKS),
            parity: av::Parity::Progressive,
            aligned: true,
            start_cut: None,
            complete: true,
            standard: av::VideoStandard::Ntsc,
            aperture: av::Aperture::FullRaster,
        };
        let width = usize::from(SOURCE_WIDTH);
        let mut lines = Vec::new();
        let mut spans = Vec::new();
        let mut codes = vec![av::PixelCode(0xfff); width * usize::from(LINES_PER_FIELD)];
        for y in 0..LINES_PER_FIELD {
            let first = u32::from(y);
            lines.push(top_host_api::Line {
                source: top_host_api::SourceId(av::SourceId::GameGear as u32),
                raster: y,
                origin: Time::md(first.into()),
                spans: first..first + 1,
            });
            spans.push(av::SourceSpan {
                start: 0,
                period: DOT_PERIOD.into(),
                count: SOURCE_WIDTH,
                first: first * u32::from(SOURCE_WIDTH),
            });
        }
        for (x, y, code) in [
            (48, 24, 0x00f),
            (207, 24, 0x0f0),
            (48, 167, 0xf00),
            (207, 167, 0x123),
        ] {
            codes[y * width + x] = av::PixelCode(code);
        }
        surface.resolve(
            &top_host_api::Field {
                info,
                lines: &lines,
                spans: &spans,
                codes: &codes,
                select: &[],
            },
            crate::video::GG_RGB444,
        );
        let frame = surface.frame(&info);
        assert_eq!((frame.width, frame.height, frame.pitch), (160, 144, 1024));
        assert_eq!(
            frame.aspect,
            Ratio {
                numerator: 10,
                denominator: NonZeroU64::new(9).unwrap()
            }
        );
        for (x, y, rgb) in [
            (0, 0, 0x00ff_0000u32),
            (159, 0, 0x0000_ff00),
            (0, 143, 0x0000_00ff),
            (159, 143, 0x0033_2211),
        ] {
            let pixel = y * 1024 + x * 4;
            assert_eq!(&frame.pixels[pixel..pixel + 4], &rgb.to_ne_bytes());
        }
    }

    #[test]
    fn timestamped_pads_pause_start_and_warm_reset() {
        for board in [SMS, GG] {
            let gg = board.is_gg();
            let mut program = vec![0; 0x70];
            program[..11]
                .copy_from_slice(&[0xdb, 0xdc, 0x32, 0, 0xc1, 0xdb, 0x00, 0x32, 1, 0xc1, 0x76]);
            program[0x66..0x6d].copy_from_slice(&[0x3e, 0x77, 0x32, 2, 0xc1, 0xed, 0x45]);
            let mut session = boot(board, &program, 1);
            pad(&mut session, 0, 0, 1 << 4 | 1).unwrap();
            assert_eq!(pad(&mut session, 0, 1, 1 << 4).is_ok(), !gg);
            // After the program has sampled its pads, raise Pause or Start.
            // Restart with the console pin already held for the GG poll.
            pad(
                &mut session,
                if gg { 1 } else { 10_000 },
                0,
                1 << 4 | 1 | 1 << 3,
            )
            .unwrap();
            capture(&mut session, ExecutionPhase::Retained);
            let ram = session.work_ram();
            assert_eq!(ram[0x100], if gg { 0xee } else { 0xae });
            if gg {
                assert_eq!(&ram[0x101..0x103], &[0x40, 0xf0]);
            } else {
                assert_eq!(ram[0x102], 0x77);
            }
            assert_eq!(pad(&mut session, 1, 0, 0), Err(EventError::Past));
            let cut = session.cut();
            assert_eq!(
                session.reset(ResetKind::PowerOn),
                Err(EventError::Unsupported)
            );
            session.reset(ResetKind::Soft).unwrap();
            assert_eq!(session.cut(), cut);
            assert_eq!(session.work_ram()[0x100], if gg { 0xee } else { 0xae });
            let pending = bytes(&mut session, StateContext::File);
            let mut fresh = boot(board, &program, 2);
            fresh
                .load_state(StateContext::File, StateSource::Bytes(&pending))
                .unwrap();
            session
                .system
                .play(
                    Time::md(cut.edge + 1),
                    &mut session.staging,
                    &mut (),
                    &mut (),
                )
                .unwrap();
            assert_eq!(session.system.sms_cpu().regs.pc, 0);
            assert_eq!(session.work_ram()[0], 0xab);
            assert_eq!(&session.work_ram()[0x100..0x103], &[0xf0; 3]);
            let pcm = capture(&mut session, ExecutionPhase::Retained);
            assert_eq!(pcm.0[0].0, 802);
            assert_eq!(capture(&mut fresh, ExecutionPhase::Retained), pcm);
            // The pads are outside the console, so their buttons stay held.
            assert_eq!(session.work_ram()[0x100], if gg { 0xee } else { 0xae });
            assert_eq!(session.work_ram()[0x102], 0xf0);
        }
    }

    #[test]
    fn pal_overscan_includes_both_tv_borders() {
        let mut session = SmsSettings::new(PAL2)
            .with_overscan(true)
            .load(Box::from([0x76]), None, None, NonZeroU64::MIN)
            .unwrap();
        let av = session.av_info();
        assert_eq!((av.width, av.height), (256, 294));
        capture(&mut session, ExecutionPhase::Retained);
        let info = session.field_info.unwrap();
        assert_eq!(info.standard, av::VideoStandard::Pal);
        assert_eq!(session.board().lines_per_field(), 313);
    }

    #[test]
    fn explicit_board_overrides_caller_wiring() {
        let settings = SmsSettings::new(SMS).with_cartridge_board(
            top_core::cartridge::sms::BoardChoice::from_key("sms-linear"),
        );
        let sega = Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8));
        let load = |settings: SmsSettings| {
            settings
                .load(Box::from([0x76]), Some(sega), None, NonZeroU64::MIN)
                .unwrap()
        };
        assert!(load(settings).battery_ram().is_none());
        assert!(load(SmsSettings::new(SMS)).battery_ram().is_some());
    }

    #[test]
    fn pal_field_cuts_and_pcm_follow_the_exact_cumulative_grid() {
        const PAL_FIELD: u64 = 3_211_380;
        const PAL_HZ: u64 = 3 * 53_203_424;
        for board in [PAL1, PAL2] {
            let mut session = boot(board, TONE, 1);
            let av = session.av_info();
            assert_eq!(
                av.fps.numerator * PAL_FIELD,
                av.fps.denominator.get() * PAL_HZ
            );
            assert_eq!(session.ticks_per_second().get(), PAL_HZ);
            assert_eq!((av.width, av.height), (256, 192));
            assert_eq!(av.sample_rate, PCM_RATE);
            let mut next = 0;
            for field in 1..=24 {
                let pcm = capture(&mut session, ExecutionPhase::Retained);
                let end = field * PAL_FIELD;
                assert_eq!(session.cut(), Time::md(end));
                assert_eq!(session.field_info.unwrap().standard, av::VideoStandard::Pal);
                for (index, _) in pcm.0 {
                    assert_eq!(index, next);
                    next += 1;
                }
                assert_eq!(next, (end * 48_000).div_ceil(PAL_HZ));
            }
        }
    }

    #[test]
    fn pal_state_identity_rejects_ntsc_and_the_other_pal_board_atomically() {
        let mut source = boot(PAL2, TONE, 1);
        capture(&mut source, ExecutionPhase::Retained);
        let mut slot = source.new_slot();
        source.save_slot(&mut slot).unwrap();
        for board in [SMS, PAL1] {
            let mut live = boot(board, TONE, 2);
            let before = bytes(&mut live, StateContext::SameBinary);
            assert_eq!(live.load_slot(&mut slot), Err(StateError::Incompatible));
            for context in [StateContext::SameBinary, StateContext::File] {
                let foreign = bytes(&mut source, context);
                assert_eq!(
                    live.load_state(context, StateSource::Bytes(&foreign)),
                    Err(StateError::Incompatible)
                );
                assert_eq!(bytes(&mut live, StateContext::SameBinary), before);
            }
        }
    }

    #[test]
    fn sg_sc_battery_manifest_saves_are_separate_and_sc_regions_share() {
        use top_core::cartridge::sms::SgWiring;

        let mut rom = vec![0; 0x8000];
        rom[0] = 0x76;
        let manifest = Board::sg_battery(SgWiring::Othello);
        let boot = |board| {
            SmsSettings::new(board)
                .load(rom.clone().into(), manifest, None, NonZeroU64::MIN)
                .unwrap()
        };
        let sg = boot(crate::SmsBoard::Sg1000Ntsc);
        let sg_ii = boot(crate::SmsBoard::Sg1000IiNtsc);
        let sc = boot(crate::SmsBoard::Sc3000Ntsc);
        let pal = boot(crate::SmsBoard::Sc3000Pal);
        assert!(sg.battery_save_filename().unwrap().starts_with("sg-"));
        assert!(sc.battery_save_filename().unwrap().starts_with("sc-"));
        assert_eq!(
            sg.battery_ram().unwrap().key,
            sg_ii.battery_ram().unwrap().key
        );
        assert_eq!(
            sc.battery_ram().unwrap().key,
            pal.battery_ram().unwrap().key
        );
        assert_ne!(sg.battery_ram().unwrap().key, sc.battery_ram().unwrap().key);
        assert!(sc.volatile_cart_ram().is_none());

        let sms = SmsSettings::new(SMS)
            .load(
                rom.clone().into(),
                Some(Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8))),
                None,
                NonZeroU64::MIN,
            )
            .unwrap();
        let gg = SmsSettings::new(GG)
            .load(
                rom.into(),
                Some(Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8))),
                None,
                NonZeroU64::MIN,
            )
            .unwrap();
        assert!(sms.battery_save_filename().unwrap().starts_with("sms-"));
        assert!(gg.battery_save_filename().unwrap().starts_with("gg-"));
    }

    #[test]
    fn basic_ii_a_states_refuse_basic_ii_b_before_mutating_its_ram() {
        use top_core::cartridge::sms::BoardChoice;
        let boot = |key| {
            SmsSettings::new(crate::SmsBoard::Sc3000Ntsc)
                .with_cartridge_board(BoardChoice::from_key(key))
                .load(vec![0x76; 0x8000].into(), None, None, NonZeroU64::MIN)
                .unwrap()
        };
        let mut source = boot("sc-basic-ii-a");
        let mut target = boot("sc-basic-ii-b");
        capture(&mut source, ExecutionPhase::Retained);
        let (_, _, ram) = target.volatile_cart_ram().unwrap();
        let first_page = ram.len().min(top_core::PAGE);
        target.import_cart_page(0, &vec![0x42; first_page]).unwrap();
        let before = bytes(&mut target, StateContext::SameBinary);
        let mut slot = source.new_slot();
        source.save_slot(&mut slot).unwrap();
        assert_eq!(target.load_slot(&mut slot), Err(StateError::Incompatible));
        assert_eq!(bytes(&mut target, StateContext::SameBinary), before);
        for context in [StateContext::SameBinary, StateContext::File] {
            let other = bytes(&mut source, context);
            assert_eq!(
                target.load_state(context, StateSource::Bytes(&other)),
                Err(StateError::Incompatible)
            );
            assert_eq!(bytes(&mut target, StateContext::SameBinary), before);
        }
    }

    #[test]
    fn discrete_states_refuse_other_system_region_and_basic_ram_layout_atomically() {
        use crate::SmsBoard::{Sc3000Ntsc, Sc3000Pal, Sg1000Ntsc};
        use top_core::cartridge::sms::BoardChoice;
        let boot = |(board, key)| {
            SmsSettings::new(board)
                .with_cartridge_board(BoardChoice::from_key(key))
                .load(vec![0x76; 0x8000].into(), None, None, NonZeroU64::MIN)
                .unwrap()
        };
        for (a, b) in [
            ((Sg1000Ntsc, "auto"), (Sc3000Ntsc, "auto")),
            ((Sc3000Ntsc, "auto"), (Sc3000Pal, "auto")),
            (
                (Sc3000Ntsc, "sc-basic-iii-a"),
                (Sc3000Ntsc, "sc-basic-iii-b"),
            ),
        ] {
            for (from, to) in [(a, b), (b, a)] {
                let mut source = boot(from);
                let mut target = boot(to);
                capture(&mut source, ExecutionPhase::Retained);
                let before = bytes(&mut target, StateContext::SameBinary);
                let mut slot = source.new_slot();
                source.save_slot(&mut slot).unwrap();
                assert_eq!(target.load_slot(&mut slot), Err(StateError::Incompatible));
                assert_eq!(bytes(&mut target, StateContext::SameBinary), before);
                for context in [StateContext::SameBinary, StateContext::File] {
                    let foreign = bytes(&mut source, context);
                    assert_eq!(
                        target.load_state(context, StateSource::Bytes(&foreign)),
                        Err(StateError::Incompatible)
                    );
                    assert_eq!(bytes(&mut target, StateContext::SameBinary), before);
                }
            }
        }
    }

    #[test]
    fn slot_positional_and_file_replay_at_an_exclusive_mid_field_cut() {
        for board in [SMS, GG, PAL1, PAL2] {
            for cut in [1, 2026, 40_123] {
                let mut reference = boot(board, TONE, 1);
                let full = capture(&mut reference, ExecutionPhase::Retained);
                let end_state = bytes(&mut reference, StateContext::SameBinary);
                let mut original = boot(board, TONE, 2);
                let (_, interval) = original.system.predict_field().unwrap();
                let (mut video, pcm, _) = original.capture.start(0, None, None);
                original
                    .system
                    .play(Time::md(cut), &mut original.staging, &mut video, pcm)
                    .unwrap();
                let prefix_samples = pcm.frames.len();
                assert!(
                    pcm.frames
                        .iter()
                        .copied()
                        .eq(full.0[..prefix_samples].iter().map(|(_, frame)| *frame))
                );
                original.staging.partial = Some((interval, video.prefix()));

                let mut slot = original.new_slot();
                original.save_slot(&mut slot).unwrap();
                let positional = bytes(&mut original, StateContext::SameBinary);
                let file = bytes(&mut original, StateContext::File);

                assert_eq!(capture(&mut original, ExecutionPhase::Retained), full);
                assert_eq!(original.digests(), reference.digests());
                assert_eq!(bytes(&mut original, StateContext::SameBinary), end_state);
                original.load_slot(&mut slot).unwrap();
                let suffix = capture(&mut original, ExecutionPhase::Retained);
                assert_eq!(suffix.0, full.0[prefix_samples..]);

                for ctx in [StateContext::SameBinary, StateContext::File] {
                    let mut fresh = boot(board, TONE, 3);
                    let input = if ctx == StateContext::File {
                        &file
                    } else {
                        &positional
                    };
                    fresh.load_state(ctx, StateSource::Bytes(input)).unwrap();
                    assert_eq!(fresh.cut(), Time::md(cut));
                    assert_eq!(capture(&mut fresh, ExecutionPhase::Retained), suffix);
                    assert_eq!(bytes(&mut fresh, StateContext::SameBinary), end_state);
                }
                let mut fresh_slot = boot(board, TONE, 4);
                fresh_slot.load_slot(&mut slot).unwrap();
                assert_eq!(capture(&mut fresh_slot, ExecutionPhase::Retained), suffix);
                assert_eq!(bytes(&mut fresh_slot, StateContext::SameBinary), end_state);
            }
        }
    }

    #[test]
    fn foreign_and_versioned_bad_states_are_atomic_including_sram() {
        let mut live = battery(SMS, SramSize::KiB8, 0x56, None);
        capture(&mut live, ExecutionPhase::Retained);
        let before = bytes(&mut live, StateContext::SameBinary);
        let mut other = battery(GG, SramSize::KiB8, 0x56, None);
        let mut slot = other.new_slot();
        other.save_slot(&mut slot).unwrap();
        assert_eq!(live.load_slot(&mut slot), Err(StateError::Incompatible));
        for ctx in [StateContext::SameBinary, StateContext::File] {
            let foreign = bytes(&mut other, ctx);
            assert_eq!(
                live.load_state(ctx, StateSource::Bytes(&foreign)),
                Err(StateError::Incompatible)
            );
            let mut bad = bytes(&mut live, ctx);
            if ctx == StateContext::File {
                bad[5] = 0xff;
            } else {
                bad[13] ^= 0xff;
            }
            assert!(live.load_state(ctx, StateSource::Bytes(&bad)).is_err());
            assert_eq!(bytes(&mut live, StateContext::SameBinary), before);
            assert_eq!(live.battery_ram().unwrap().bytes[0], 0x56);
        }
    }

    fn battery(
        board: crate::SmsBoard,
        size: SramSize,
        value: u8,
        save: Option<SmsBatterySave<'_>>,
    ) -> SmsSession {
        let program = [
            0x3e, 8, 0x32, 0xfc, 0xff, // Select SRAM.
            0x3e, value, 0x32, 0, 0x80, // Store byte 0.
            0x76,
        ];
        SmsSettings::new(board)
            .load(
                program.as_slice().into(),
                Some(Board::sega(SegaWiring::Pages3, Some(size))),
                save,
                NonZeroU64::MIN,
            )
            .unwrap()
    }

    #[test]
    fn only_confirmed_battery_bytes_reopen_under_the_full_key() {
        let mut session = battery(SMS, SramSize::KiB8, 0x44, None);
        assert!(session.save_write().is_none());
        let mut initial = session.new_slot();
        session.save_slot(&mut initial).unwrap();
        capture(&mut session, ExecutionPhase::Speculative);
        assert_eq!(session.battery_ram().unwrap().bytes[0], 0x44);
        assert!(session.save_write().is_none());
        session.load_slot(&mut initial).unwrap();
        capture(&mut session, ExecutionPhase::Retained);
        let offered = session.save_write().unwrap().clone();
        assert_eq!(offered.pages()[0].bytes[0], 0x44);
        assert!(session.acknowledge_save(offered.id(), WriteAck::Complete));
        let key = session.battery_ram().unwrap().key;
        let reopened = battery(
            SMS,
            SramSize::KiB8,
            0x44,
            Some(SmsBatterySave {
                key,
                bytes: session.persisted_save(),
            }),
        );
        assert_eq!(reopened.battery_ram().unwrap().bytes[0], 0x44);
        let name = session.battery_save_filename();
        assert_eq!(name, reopened.battery_save_filename());
        assert_ne!(
            name,
            battery(GG, SramSize::KiB8, 0x44, None).battery_save_filename()
        );
        assert_ne!(
            name,
            battery(SMS, SramSize::KiB16, 0x44, None).battery_save_filename()
        );
        assert_ne!(
            name,
            battery(SMS, SramSize::KiB8, 0x45, None).battery_save_filename()
        );
        session.reset(ResetKind::Soft).unwrap();
        session
            .system
            .play(
                Time::md(session.cut().edge + 1),
                &mut session.staging,
                &mut (),
                &mut (),
            )
            .unwrap();
        assert_eq!(session.battery_ram().unwrap().bytes[0], 0x44);
    }

    #[test]
    fn memory_search_finds_a_stored_byte_and_ends_with_the_timeline() {
        use top_host_api::{
            AddressSpace, DebugError, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
            MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth,
            Probe,
        };
        const WRAM: AddressSpace = AddressSpace(4);

        // Store $2A at $C007, then halt.
        let mut session = boot(SMS, &[0x3e, 0x2a, 0x32, 0x07, 0xc0, 0x76], 1);
        let request = MemorySearchRequest {
            space: WRAM,
            address: 0,
            len: 0x10,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Byte,
                endian: MemorySearchEndian::Little,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Unknown,
        };
        assert_eq!(session.memory_search_start(request).unwrap().total, 16);
        let outcome = session.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Pcm::default(),
                effects: &mut Effects,
            },
        );
        assert!(matches!(outcome, RunOutcome::FrameDone));
        let summary = session
            .memory_search_refine(MemorySearchRefinement::Changed)
            .unwrap();
        assert_eq!(summary.total, 1);
        let page = session.memory_search_page(0, 8).unwrap();
        assert_eq!((page.rows[0].address, page.rows[0].value), (7, 0x2a));

        session.memory_search_clear().unwrap();
        assert_eq!(
            session.memory_search_refine(MemorySearchRefinement::Changed),
            Err(DebugError::Unavailable)
        );
        session.memory_search_start(request).unwrap();
        session.reset(ResetKind::Soft).unwrap();
        assert_eq!(
            session.memory_search_page(0, 1),
            Err(DebugError::Unavailable)
        );
    }

    #[test]
    fn debugger_edits_reach_exactly_the_memories_listed_as_editable() {
        use top_host_api::{AddressSpace, DebugError, Probe};
        const ROM: AddressSpace = AddressSpace(3);
        const VRAM: AddressSpace = AddressSpace(5);
        const CRAM: AddressSpace = AddressSpace(6);
        const SRAM: AddressSpace = AddressSpace(7);
        const RAM: [AddressSpace; 4] = [AddressSpace(4), VRAM, CRAM, SRAM];

        for board in [SMS, GG] {
            // Without cartridge RAM there is no SRAM to list or to edit.
            let mut plain = boot(board, &[0x76], 1);
            assert_eq!(plain.editable_spaces(), RAM[..3]);
            assert_eq!(
                plain.edit_memory(SRAM, 0, &[1]),
                Err(DebugError::Unavailable)
            );

            let mut session = battery(board, SramSize::KiB8, 0x44, None);
            capture(&mut session, ExecutionPhase::Retained);
            assert_eq!(session.editable_spaces(), RAM);
            assert_eq!(session.searchable_spaces(), [&[ROM][..], &RAM].concat());
            for (space, _) in session.address_spaces().to_vec() {
                let editable = RAM.contains(&space);
                let counted = session.outside_writes();
                let epoch = session.system.debug_epoch();
                let result = session.edit_memory(space, 2, &[0x15, 0x0a]);
                assert_eq!(result.is_ok(), editable, "{space:?}: {result:?}");
                let changes = u64::from(editable);
                assert_eq!(session.outside_writes(), counted + changes);
                assert_eq!(session.system.debug_epoch(), epoch + changes);
                if !editable {
                    continue;
                }
                let mut back = [0; 2];
                session.peek(space, 2, &mut back).unwrap();
                assert_eq!(back, [0x15, 0x0a]);

                // The same bytes again change and count nothing.
                session.edit_memory(space, 2, &back).unwrap();
                assert_eq!(session.outside_writes(), counted + 1);
                assert_eq!(session.system.debug_epoch(), epoch + 1);

                // A range over the end is refused whole.
                let len = session.memory_len(space).unwrap();
                let before = bytes(&mut session, StateContext::SameBinary);
                assert_eq!(
                    session.edit_memory(space, len - 1, &[0xff; 2]),
                    Err(DebugError::InvalidTarget)
                );
                assert_eq!(bytes(&mut session, StateContext::SameBinary), before);
            }
            assert_eq!(session.edit_memory(ROM, 0, &[0]), Err(DebugError::Refused));

            // CRAM keeps the bits that it stores.
            session.edit_memory(CRAM, 4, &[0xff; 2]).unwrap();
            let mut back = [0; 2];
            session.peek(CRAM, 4, &mut back).unwrap();
            let stored = if board.is_gg() {
                [0xff, 0x0f]
            } else {
                [0x3f; 2]
            };
            assert_eq!(back, stored);
            // Bits that CRAM does not store change nothing.
            let counted = session.outside_writes();
            session.edit_memory(CRAM, 4, &[0xff; 2]).unwrap();
            assert_eq!(session.outside_writes(), counted);

            // A timestamped write takes only the current cut.
            let cut = session.cut();
            session.write_bytes(VRAM, 0, &[0x5a], cut).unwrap();
            assert_eq!(session.sms_vdp().unwrap().vram[0], 0x5a);
            assert_eq!(
                session.write_bytes(VRAM, 0, &[1], Time::md(cut.edge - 1)),
                Err(DebugError::Refused)
            );
            assert_eq!(
                session.write_bytes(VRAM, 0, &[1], Time::md(cut.edge + 1)),
                Err(DebugError::InvalidTarget)
            );

            session.set_integrity_mode(true).unwrap();
            assert!(session.editable_spaces().is_empty());
            let before = bytes(&mut session, StateContext::SameBinary);
            for space in RAM {
                assert_eq!(
                    session.edit_memory(space, 0, &[0x33]),
                    Err(DebugError::Refused)
                );
                assert_eq!(
                    session.write_bytes(space, 0, &[0x33], cut),
                    Err(DebugError::Refused)
                );
            }
            assert_eq!(bytes(&mut session, StateContext::SameBinary), before);
        }
    }

    #[test]
    fn a_running_program_reads_an_edited_work_ram_byte() {
        use top_host_api::{AddressSpace, Probe};
        const WRAM: AddressSpace = AddressSpace(4);

        // Copy $C007 to $C008 for ever.
        let program = [0x3a, 0x07, 0xc0, 0x32, 0x08, 0xc0, 0x18, 0xf8];
        let mut session = boot(SMS, &program, 1);
        capture(&mut session, ExecutionPhase::Retained);
        assert_ne!(session.work_ram()[8], 0x2a);
        session.edit_memory(WRAM, 7, &[0x2a]).unwrap();
        capture(&mut session, ExecutionPhase::Retained);
        assert_eq!(session.work_ram()[8], 0x2a);
    }

    #[test]
    fn sg_tablet_pointer_tracks_hover_pressure_and_lift_at_the_cut() {
        use top_host_api::GunInput;

        let path = DevicePath::port(SG_TABLET_PORT);
        let mut session = SmsSettings::new(crate::SmsBoard::Sg1000Ntsc)
            .with_cartridge_board(crate::SmsBoardChoice::from_key("sg-tablet"))
            .load(Box::from([0x76]), None, None, NonZeroU64::MIN)
            .unwrap();
        assert_eq!(session.controls(path), Some(&SG_TABLET));
        assert_eq!(session.controls(DevicePath::port(0)), None);
        let event = |port, secondary, offscreen, buttons| HostEvent {
            at: None,
            kind: HostEventKind::Gun {
                port,
                secondary,
                input: GunInput {
                    x: 90,
                    y: 120,
                    offscreen,
                    buttons,
                },
            },
        };
        let mut linear = boot(crate::SmsBoard::Sg1000Ntsc, &[0x76], 2);
        assert_eq!(linear.controls(path), None);
        assert!(linear.devices(path.port).is_empty());
        assert_eq!(linear.device(path.port), None);
        assert_eq!(session.devices(path.port)[0].id, SG_TABLET_ID);
        assert_eq!(
            linear.push_event(event(path.port, false, false, 1)),
            Err(EventError::Unsupported)
        );
        for (port, secondary) in [(0, false), (1, false), (path.port, true)] {
            assert_eq!(
                session.push_event(event(port, secondary, false, 1)),
                Err(EventError::Unsupported)
            );
        }
        let mut future = event(path.port, false, false, 1);
        future.at = Some(Time::md(1));
        assert_eq!(session.push_event(future), Err(EventError::Unsupported));
        for (offscreen, buttons, status, data) in [
            (false, 0, 1, 90),
            (false, 1, 0, 90),
            (false, 2, 1, 90),
            (true, 1, 1, 0),
        ] {
            session
                .push_event(event(path.port, false, offscreen, buttons))
                .unwrap();
            assert_eq!(session.system.sms_debug_byte(0x8000), status);
            assert_eq!(session.system.sms_debug_byte(0xa000), data);
        }
    }

    fn boot_sc_probe() -> SmsSession {
        let mut rom = vec![0; 0x100];
        let init = [0x31, 0xff, 0xc7, 0x3e, 0x92, 0xd3, 0xdf];
        rom[..init.len()].copy_from_slice(&init);
        let mut pc = init.len();
        for (row, pair) in [(0, 0), (1, 2), (6, 4), (7, 6)] {
            let scan = [
                0x3e,
                row,
                0xd3,
                0xde,
                0xdb,
                0xdc,
                0x32,
                pair,
                0xc0,
                0xdb,
                0xdd,
                0x32,
                pair + 1,
                0xc0,
            ];
            rom[pc..pc + scan.len()].copy_from_slice(&scan);
            pc += scan.len();
        }
        rom[pc..pc + 3].copy_from_slice(&[0xc3, 7, 0]);
        rom[0x66..0x71]
            .copy_from_slice(&[0xf5, 0x3a, 8, 0xc0, 0x3c, 0x32, 8, 0xc0, 0xf1, 0xed, 0x45]);
        SmsSettings::new(crate::SmsBoard::Sc3000Ntsc)
            .load(rom.into_boxed_slice(), None, None, NonZeroU64::MIN)
            .unwrap()
    }

    #[test]
    fn sc_declared_keys_match_legacy_sc_keyboard() {
        let mut legacy = boot_sc_probe();
        let mut declared = boot_sc_probe();
        assert_eq!(declared.keys(DevicePath::CONSOLE), Some(&SC_KEYBOARD));
        assert_eq!(declared.keys(DevicePath::port(0)), None);
        assert_eq!(declared.key_state(DevicePath::CONSOLE), Some(KeySet::EMPTY));

        let step_both = |legacy: &mut SmsSession, declared: &mut SmsSession, codes: &[u8]| {
            let mut rows = [0u16; 7];
            let mut reset = false;
            let mut down = KeySet::EMPTY;
            for &code in codes {
                down = down.with(code);
                if code == SC_RESET {
                    reset = true;
                } else {
                    rows[usize::from(code >> 4)] |= 1 << (code & 15);
                }
            }
            legacy
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::ScKeyboard { rows, reset },
                })
                .unwrap();
            declared
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Keys {
                        path: DevicePath::CONSOLE,
                        down,
                    },
                })
                .unwrap();
            assert_eq!(declared.key_state(DevicePath::CONSOLE), Some(down));
            assert_eq!(legacy.key_state(DevicePath::CONSOLE), Some(down));
            capture(legacy, ExecutionPhase::Retained);
            capture(declared, ExecutionPhase::Retained);
            assert_eq!(declared.work_ram(), legacy.work_ram());
            assert_eq!(
                bytes(declared, StateContext::SameBinary),
                bytes(legacy, StateContext::SameBinary)
            );
        };

        for spec in SC_KEYBOARD.keys {
            step_both(&mut legacy, &mut declared, &[spec.code]);
        }
        for pair in [[0x02, 0x6b], [0x12, SC_RESET], [0x00, 0x56], [0x6a, 0x68]] {
            step_both(&mut legacy, &mut declared, &pair);
        }
        step_both(&mut legacy, &mut declared, &[]);
    }

    #[test]
    fn sc_declared_keys_refuse_invalid_events_and_restore_on_load() {
        // Non-SC boards report no declared keys and refuse Keys.
        let mut sms = SmsSettings::new(crate::SmsBoard::Sms2ExportNtsc)
            .load(vec![0; 0x8000].into(), None, None, NonZeroU64::MIN)
            .unwrap();
        assert_eq!(sms.keys(DevicePath::CONSOLE), None);
        assert_eq!(sms.key_state(DevicePath::CONSOLE), None);
        assert_eq!(
            sms.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Keys {
                    path: DevicePath::CONSOLE,
                    down: KeySet::EMPTY.with(0x02),
                },
            }),
            Err(EventError::Unsupported)
        );

        let mut declared = boot_sc_probe();
        capture(&mut declared, ExecutionPhase::Retained);
        let before = bytes(&mut declared, StateContext::SameBinary);
        assert_eq!(
            declared.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Keys {
                    path: DevicePath::port(0),
                    down: KeySet::EMPTY.with(0x02),
                },
            }),
            Err(EventError::Unsupported)
        );
        for bad in [0x09, 0x44, 0x57, 0x71, 0x7f] {
            assert_eq!(
                declared.push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Keys {
                        path: DevicePath::CONSOLE,
                        down: KeySet::EMPTY.with(bad),
                    },
                }),
                Err(EventError::Refused)
            );
        }
        let cut = declared.cut();
        for (edge, err) in [
            (cut.edge - 1, EventError::Past),
            (cut.edge + 1, EventError::Refused),
        ] {
            assert_eq!(
                declared.push_event(HostEvent {
                    at: Some(Time { edge, ..cut }),
                    kind: HostEventKind::Keys {
                        path: DevicePath::CONSOLE,
                        down: KeySet::EMPTY.with(0x02),
                    },
                }),
                Err(err)
            );
        }
        assert_eq!(bytes(&mut declared, StateContext::SameBinary), before);

        // Save with keys held, release, reload -> key_state restores them.
        let held = KeySet::EMPTY.with(0x02).with(0x6b).with(SC_RESET);
        declared
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Keys {
                    path: DevicePath::CONSOLE,
                    down: held,
                },
            })
            .unwrap();
        capture(&mut declared, ExecutionPhase::Retained);
        let saved = bytes(&mut declared, StateContext::File);
        declared
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Keys {
                    path: DevicePath::CONSOLE,
                    down: KeySet::EMPTY,
                },
            })
            .unwrap();
        capture(&mut declared, ExecutionPhase::Retained);
        assert_eq!(declared.key_state(DevicePath::CONSOLE), Some(KeySet::EMPTY));
        declared
            .load_state(StateContext::File, StateSource::Bytes(&saved))
            .unwrap();
        assert_eq!(declared.key_state(DevicePath::CONSOLE), Some(held));
    }
}

#[cfg(test)]
mod enhanced_psg_tests {
    use core::num::NonZeroU64;

    use crate::{IntegrityClaim, SmsBoard, SmsSettings};
    use top_host_api::{DebugError, ENHANCED_PSG_COLD_BOOT};

    fn boot(enabled: bool) -> crate::SmsSession {
        SmsSettings::new(SmsBoard::Sms2ExportNtsc)
            .with_enhanced_psg(enabled)
            .load(
                alloc::vec![0x76].into_boxed_slice(),
                None,
                None,
                NonZeroU64::MIN,
            )
            .unwrap()
    }

    #[test]
    fn enhanced_psg_is_part_of_session_identity() {
        let enhanced_id = boot(true).session_identity();
        let accurate_id = boot(false).session_identity();
        assert_eq!(accurate_id.behaviour_epoch, 22);
        assert_eq!(enhanced_id.behaviour_epoch, 23);
        assert_eq!(enhanced_id.enhanced_psg, Some(2));
        assert_eq!(accurate_id.enhanced_psg, None);
        assert_eq!(enhanced_id.check(accurate_id), Err("Enhanced PSG"));
        assert_eq!(enhanced_id.check(boot(true).session_identity()), Ok(()));
    }

    fn check_integrity_claim(claim: IntegrityClaim) {
        let mut enhanced = boot(true);
        let mut accurate = boot(false);
        assert_eq!(
            enhanced.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(ENHANCED_PSG_COLD_BOOT)),
        );
        assert!(!enhanced.integrity_mode());
        assert_eq!(accurate.enter_integrity_claim(claim), Ok(()));
        accurate.set_integrity_mode(false).unwrap();
        assert_eq!(
            accurate.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
    }

    #[test]
    fn enhanced_psg_blocks_hardcore() {
        check_integrity_claim(IntegrityClaim::Hardcore);
    }

    #[test]
    fn enhanced_psg_blocks_ranked_netplay() {
        check_integrity_claim(IntegrityClaim::Ranked);
    }

    #[test]
    fn enhanced_psg_blocks_verified_replay() {
        check_integrity_claim(IntegrityClaim::Verify);
    }

    #[test]
    fn gate_p_conformance_sms() {
        use crate::PaletteEdit;
        use top_host_api::{
            CoreSession, StateContext, StateError, StateSink, StateSource, StateToken,
        };

        struct Bytes(alloc::vec::Vec<u8>);
        impl StateSink for Bytes {
            fn write(&mut self, data: &[u8]) -> Result<(), StateError> {
                self.0.extend_from_slice(data);
                Ok(())
            }
        }

        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            let mut s = boot(false);
            s.enter_integrity_claim(claim).unwrap();
            assert_eq!(s.active_integrity_claim(), Some(claim));
            assert!(s.probe().is_none());
            let mut saved = Bytes(alloc::vec::Vec::new());
            assert_eq!(
                s.save_state(StateContext::File, &mut saved),
                Ok(StateToken::Unmanaged)
            );
            assert_eq!(
                s.load_state(StateContext::File, StateSource::Bytes(&saved.0)),
                Err(StateError::Refused)
            );
            assert_eq!(
                s.import_work_page(0, &[1; top_state::PAGE]),
                Err(top_state::PageImportError::MissingBlock)
            );
            assert_eq!(
                s.edit_palette(PaletteEdit::Set {
                    index: 0,
                    word: 0,
                    locked: false,
                }),
                Err(DebugError::Refused)
            );
            assert_eq!(
                s.set_cheats(top_cheats::Patches::from_patches([
                    top_cheats::Patch::RamByte {
                        address: 0xc000,
                        value: 1,
                    },
                ])),
                top_cheats::Support {
                    rom: false,
                    ram: false,
                }
            );
            assert_eq!(s.active_integrity_claim(), Some(claim));

            s.leave_integrity_claim();
            assert_eq!(s.active_integrity_claim(), None);
            assert_eq!(
                s.enter_integrity_claim(claim),
                Err(DebugError::IntegrityRequiresColdBoot)
            );
            s.load_state(StateContext::File, StateSource::Bytes(&saved.0))
                .unwrap();
            assert_eq!(s.active_integrity_claim(), None);
        }

        let mut tainted = boot(false);
        tainted.import_work_page(0, &[1; top_state::PAGE]).unwrap();
        assert_eq!(
            tainted.enter_integrity_claim(IntegrityClaim::Hardcore),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        tainted.set_integrity_mode(true).unwrap();
        assert!(tainted.integrity_mode());
        assert_eq!(tainted.active_integrity_claim(), None);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS native session (ADR-0039 §§6–8).

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU16, NonZeroU64};
use sha2::{Digest, Sha256};
use top_core::{
    Play, Slot, System,
    a8::{
        A8, A8Ext, A8SessionExt, Boot, Config, ControllerKind, FieldTarget, Machine, PowerOnError,
        RomImages, VideoStandard,
    },
    av,
    cartridge::a8::Resolution,
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DebugStop, EventError, ExecutionPhase,
    FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, StopDetail, StopReason, Time,
    VideoOut, a8,
};
use top_state::file::{DEFAULT_SEED, FillProfile};

use crate::{
    Capture, FrameDigests, NativeSession, SessionSystem, Surface,
    a5200::rules::{Goal, PendingStep},
    debug::a2600_collect::Collected,
    system::{SAMPLE_RATE, stopped},
};

mod cheats;
mod chips;
mod claims;
mod collect;
mod controls;
mod debug;
mod faults;
mod input;
mod keys;
mod memory;
mod movie;
mod mutation;
mod observe;
mod palette;
mod present;
mod state;
mod symbols;

pub use claims::{A8Operation, A8Refusal, A8RefusalReason};
pub use controls::{
    A8_EMPTY, A8_GUN_BEAM, A8_JOYSTICK, A8_LIGHT_GUN, A8_OPTION_BIT, A8_PADDLES, A8_SELECT_BIT,
    A8_START_BIT, CONSOLE, JOYSTICK, LIGHT_GUN, PADDLES,
};
pub use input::A8EventError;
pub use keys::KEYBOARD;
pub use movie::{A8GuestEvent, A8Movie, A8MovieError, A8MoviePosition};
pub use palette::a8_pal_colour;
pub use present::{A8Crop, A8NtscPicture, A8PalPicture};
pub use state::A8Checkpoint;
pub use top_core::a8::ConsoleContact;

/// The part of the raster shown: `active` or `full`. Live.
pub const A8_CROP_KEY: &str = "a8.crop";
/// The picture's shape: `television` or `square`. Live.
pub const A8_ASPECT_KEY: &str = "a8.aspect";
/// Run-ahead depth in fields: `0`, `1` or `2`. Live.
pub const A8_RUN_AHEAD_KEY: &str = "a8.run_ahead";

pub use top_probe::a8::Symbols as A8Symbols;

pub type A8Session = NativeSession<A8>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum A8Seed {
    #[default]
    Default,
    Host(u64),
    User(u64),
}

impl A8Seed {
    #[must_use]
    pub const fn value(self) -> u64 {
        match self {
            Self::Default => DEFAULT_SEED,
            Self::Host(seed) | Self::User(seed) => seed,
        }
    }
}

/// Supplied by the host content resolver. Only verified stock images qualify
/// for restricted play (ADR-0039 §7).
/// Source hashes are ordered OS, BASIC, game. One combined source can supply
/// all three mapped roles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A8FirmwareOrigin {
    Stock {
        sources: [Option<[u8; 32]>; 3],
    },
    Test,
    Other,
    /// The bundled cartridge OS. The mapped hashes live in `A8Identity`.
    Open,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A8CartridgeIdentity {
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
    pub scheme: top_core::cartridge::a8::Scheme,
    pub provenance: top_core::cartridge::a8::Provenance,
    pub header: top_core::cartridge::a8::HeaderEvidence,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct A8Boot {
    pub config: Config,
    pub ports: [ControllerKind; 2],
    pub seed: A8Seed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A8Identity {
    pub machine: [u8; 4],
    pub fingerprint: [u8; 16],
    pub firmware: [Option<[u8; 32]>; 3],
    pub firmware_origin: A8FirmwareOrigin,
    pub cartridge: Option<A8CartridgeIdentity>,
    pub video: VideoStandard,
    pub ram_kib: u16,
    pub boot: Boot,
    pub ports: [ControllerKind; 2],
    pub seed: A8Seed,
    pub fill: FillProfile,
    pub initial_digest: u64,
    pub build: &'static str,
    pub epoch: u32,
    pub schema: u64,
    pub cut: &'static str,
}

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

#[derive(Default)]
pub struct A8Settings {
    crop: A8Crop,
    square_pixels: bool,
}

impl A8Settings {
    fn shaped<'a>(&self, frame: FrameRef<'a>) -> FrameRef<'a> {
        if !self.square_pixels {
            return frame;
        }
        FrameRef {
            aspect: ratio(u64::from(frame.width), u64::from(frame.height.max(1))),
            ..frame
        }
    }
}

impl OptionSet for A8Settings {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &[]
    }
    fn value(&self, _: &str) -> Option<&str> {
        None
    }
}

#[derive(Default)]
struct Picture {
    ntsc: A8NtscPicture,
    pal: A8PalPicture,
}

impl Picture {
    fn clear(&mut self) {
        self.ntsc.clear();
        self.pal.clear();
    }

    fn render(&mut self, field: &av::Field<'_>, crop: A8Crop) {
        match field.info.standard {
            av::VideoStandard::Ntsc => {
                self.ntsc.render(field, crop);
            }
            av::VideoStandard::Pal => {
                self.pal.render(field, crop);
            }
            av::VideoStandard::Secam | av::VideoStandard::PalM => {}
        }
    }

    fn frame(&self, standard: VideoStandard) -> Option<FrameRef<'_>> {
        match standard {
            VideoStandard::Ntsc => self.ntsc.frame(),
            VideoStandard::Pal => self.pal.frame(),
        }
    }
}

pub struct A8Staging {
    recovery: Slot<Machine>,
    equality: Slot<Machine>,
    inspect: Option<top_core::Inspect<observe::A8Observer>>,
    debug_serial: u64,
    collected: Collected,
    symbols: A8Symbols,
    symbol_diagnostics: Vec<String>,
    memory: mutation::Memory,
    /// The debugger's address spaces, fixed by the fitted ROMs.
    spaces: Vec<(top_host_api::AddressSpace, &'static str)>,
    partial: Option<(FieldTarget, av::FieldPrefix)>,
    picture: Picture,
    ahead: Option<Prediction>,
    identity: A8Identity,
    ports: [PortDevice; 4],
    generation: u64,
    recording: Option<A8Movie>,
    playback: Option<movie::Playback>,
    /// Bounded by its fields alone.
    rewind: Option<crate::history::History<Machine>>,
}

struct Prediction {
    depth: NonZeroU8,
    slot: Slot<Machine>,
    capture: Capture,
    picture: Picture,
}

impl SessionSystem for System<A8> {
    type Composition = A8;
    type Interval = FieldTarget;
    type Staging = A8Staging;
    type Media = A8Identity;
    type Settings = A8Settings;

    fn try_install_cheats(
        &mut self,
        staging: &A8Staging,
        patches: &top_cheats::Patches,
    ) -> Option<top_cheats::Support> {
        if staging.cheats_locked() || !cheats::install(self, patches) {
            return None;
        }
        Some(top_cheats::Support::FULL)
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn predict_field(&self) -> Option<(Time, FieldTarget)> {
        self.a8_field_target().map(|field| (field.target, field))
    }

    fn field_info(&self, _: u64, field: FieldTarget) -> av::FieldInfo {
        self.a8_field_info(field).expect("completed XEGS field")
    }

    fn audio_position(&self) -> u64 {
        pcm_index(self.cut(), self.machine().profile().video())
    }

    fn staging(&self, identity: A8Identity) -> A8Staging {
        A8Staging {
            recovery: self.slot(),
            equality: self.slot(),
            inspect: None,
            debug_serial: 0,
            collected: Collected::default(),
            symbols: A8Symbols::default(),
            symbol_diagnostics: Vec::new(),
            memory: mutation::Memory::default(),
            spaces: memory::spaces(self.machine()),
            partial: None,
            picture: Picture::default(),
            ahead: None,
            identity,
            ports: [
                (0, "Disconnected"),
                (1, "Joystick"),
                (2, "Paddle Pair"),
                (3, "XG-1"),
            ]
            .map(|(id, label)| PortDevice {
                id,
                label: label.into(),
            }),
            generation: 0,
            recording: None,
            playback: None,
            rewind: None,
        }
    }

    fn surface_digest(
        staging: &A8Staging,
        _: &Surface,
        _: crate::DacProfile,
    ) -> crate::SurfaceDigest {
        let value = staging
            .picture
            .frame(staging.identity.video)
            .map_or(0, |frame| top_state::xxh64(0, frame.pixels));
        crate::SurfaceDigest {
            profile: "a8-reference",
            value,
        }
    }

    fn play(
        &mut self,
        target: Time,
        staging: &mut A8Staging,
        video: &mut impl av::FrameSink,
        audio: &mut impl av::AudioSink,
    ) -> Result<(), StopReason> {
        match self.run_a8_with_output(
            &mut Play,
            target,
            &mut staging.recovery,
            &mut av::AvSink { video, audio },
        ) {
            top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
            _ => Err(stopped(self.cut(), target)),
        }
    }
}

impl A8Session {
    /// Boot with normalized firmware and an optional resolved cartridge.
    ///
    /// # Errors
    /// Returns the machine's launch or state-validation error.
    pub fn boot(
        boot: A8Boot,
        rom: RomImages,
        firmware_origin: A8FirmwareOrigin,
        cartridge: Option<&Resolution<'_>>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        let A8Boot {
            mut config,
            ports,
            seed,
        } = boot;
        config.power.seed = seed.value();
        // A caller of the low-level boot API cannot qualify the bundled OS
        // for restricted play by supplying a stock provenance label.
        let firmware_origin = if rom.os.as_deref() == Some(&top_core::a8::OPEN_OS[..]) {
            A8FirmwareOrigin::Open
        } else {
            firmware_origin
        };
        let firmware = [&rom.os, &rom.basic, &rom.game].map(|part| {
            part.as_ref()
                .map(|bytes| Sha256::digest(bytes.as_ref()).into())
        });
        let mut system = match cartridge {
            Some(cart) => A8::power_on_with_cartridge(config, rom, cart, instance),
            None => A8::power_on(config, rom, instance),
        }?;
        system
            .a8_fit_boot_ports(ports)
            .map_err(PowerOnError::State)?;
        let (mut scratch, mut cache) = system.hash_tools();
        let initial_digest = system
            .state_hash(&mut scratch, &mut cache)
            .map_err(PowerOnError::State)?;
        let identity = A8Identity {
            machine: top_core::a8::MACHINE_TAG,
            fingerprint: system.state().identity_fingerprint(),
            firmware,
            firmware_origin,
            cartridge: cartridge.map(|cart| A8CartridgeIdentity {
                sha1: cart.sha1,
                sha256: cart.sha256,
                scheme: cart.scheme,
                provenance: cart.provenance,
                header: cart.header,
            }),
            video: config.profile.video(),
            ram_kib: config.profile.ram_kib(),
            boot: config.boot,
            ports,
            seed,
            fill: config.power.profile,
            initial_digest,
            build: env!("CARGO_PKG_VERSION"),
            epoch: system.behaviour_epoch(),
            schema: system.state().schema_digest(),
            cut: "exclusive line 248 slot 0",
        };
        let staging = Box::new(system.staging(identity));
        Ok(Self {
            system,
            staging,
            capture: arena(),
            surface: Surface::new(NonZeroU16::MIN, NonZeroU16::MIN, ratio(4, 3)),
            port_movie: None,
            palette: None,
            profile: crate::video::PLACEHOLDER,
            crop_active: false,
            settings: A8Settings::default(),
            info: CoreInfo {
                name: "TopEmu Atari XEGS".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: identity.build.into(),
                systems: vec!["Atari XEGS".into()],
                content_types: vec!["car".into()],
            },
            caps: CAPS,
            integrity_gate: crate::IntegrityGate::default(),
            next_index: 0,
            field_info: None,
            digests: None,
            cheats: top_cheats::Patches::new(),
        })
    }

    #[must_use]
    pub const fn boot_identity(&self) -> &A8Identity {
        &self.staging.identity
    }

    #[must_use]
    pub const fn machine(&self) -> &System<A8> {
        &self.system
    }

    #[must_use]
    pub const fn ticks_per_second(&self) -> NonZeroU64 {
        match self.staging.identity.video {
            VideoStandard::Ntsc => {
                const { NonZeroU64::new(VideoStandard::Ntsc.ticks_per_second()).unwrap() }
            }
            VideoStandard::Pal => {
                const { NonZeroU64::new(VideoStandard::Pal.ticks_per_second()).unwrap() }
            }
        }
    }

    #[must_use]
    pub fn native_field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        let frame = self.staging.picture.frame(self.staging.identity.video)?;
        Some(self.settings.shaped(frame))
    }

    /// Where the light gun can aim in the presented picture.
    /// `CoreSession::push_event` adds what the crop hides on the left.
    #[must_use]
    pub fn gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let picture = self.retained_picture()?;
        let source = [picture.width, picture.height];
        Some(controls::gun_geometry(self.settings.crop, source))
    }

    /// Whether the keyboard peripheral is attached.
    #[must_use]
    pub fn keyboard_connected(&self) -> bool {
        self.system.a8_keyboard_connected()
    }

    /// Start, Select and Option at the present cut.
    #[must_use]
    pub fn console_contacts(&self) -> [ConsoleContact; 3] {
        self.system.a8_console_contacts()
    }

    /// Apply one of the live options. `None` when the key is not one.
    fn set_live_option(&mut self, key: &str, value: &str) -> Option<Result<(), EventError>> {
        let unsupported = Err(EventError::Unsupported);
        Some(match (key, value) {
            (A8_CROP_KEY, "active" | "full") => {
                self.set_crop(if value == "full" {
                    A8Crop::Overscan
                } else {
                    A8Crop::Active
                });
                Ok(())
            }
            (A8_ASPECT_KEY, "television" | "square") => {
                self.settings.square_pixels = value == "square";
                Ok(())
            }
            (A8_RUN_AHEAD_KEY, "0" | "1" | "2") => {
                let depth = value.parse().ok().and_then(NonZeroU8::new);
                self.set_run_ahead(depth).map_err(|_| EventError::Refused)
            }
            (A8_CROP_KEY | A8_ASPECT_KEY | A8_RUN_AHEAD_KEY, _) => unsupported,
            _ => return None,
        })
    }

    pub fn set_crop(&mut self, crop: A8Crop) {
        // Crop changes final presentation only, including under a claim.
        if self.settings.crop != crop {
            self.settings.crop = crop;
            self.staging.picture.clear();
        }
    }

    /// # Errors
    /// Refuses speculative presentation under a claim or sealed playback.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) -> Result<(), A8Refusal> {
        if depth.is_some() {
            self.check_operation(A8Operation::Predict)?;
            if self.staging.inspect.is_some() || !self.staging.memory.freezes.is_empty() {
                return Err(A8Refusal {
                    claim: self.active_integrity_claim(),
                    reason: A8RefusalReason::DebugAttachment,
                });
            }
        }
        self.staging.ahead = depth.map(|depth| Prediction {
            depth,
            slot: self.system.slot(),
            capture: arena(),
            picture: Picture::default(),
        });
        Ok(())
    }

    fn field_target(&self) -> Option<FieldTarget> {
        self.staging
            .partial
            .map(|(field, _)| field)
            .or_else(|| self.system.a8_field_target())
    }

    fn play_to(&mut self, field: FieldTarget, target: Time) -> Result<(), StopReason> {
        let previous = self.staging.partial.map(|(_, prefix)| prefix);
        if previous.is_none() {
            cheats::apply_ram(&mut self.system, &self.cheats)
                .map_err(|_| stopped(self.system.cut(), field.target))?;
            self.apply_freezes();
        }
        let staged = &mut *self.staging;
        if previous.is_none() {
            self.capture.view = None;
            self.field_info = None;
            self.digests = None;
            staged.picture.clear();
            if let Some(inspect) = &mut staged.inspect {
                inspect.obs.clear_field();
            }
            self.capture.pcm.first = self.system.audio_position();
            self.capture.pcm.frames.clear();
            self.capture.pcm.complete = true;
        }
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        if let Some(prefix) = previous {
            writer.resume(prefix);
        }
        // A step to a known tick shortens the run instead of observing it.
        let timed = staged
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.step)
            .and_then(|step| match step.goal {
                Goal::Timing(at) if at.edge <= target.edge => Some((step, at)),
                _ => None,
            });
        if let Some(monitor) = staged
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.monitor.as_mut())
        {
            monitor.seed(self.system.machine().mixer());
        }
        let result = observe::play(
            &mut self.system,
            staged,
            timed.map_or(target, |(_, at)| at),
            &mut writer,
            &mut self.capture.pcm,
        );
        staged.partial = Some((field, writer.prefix()));
        if let Some(monitor) = staged
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.monitor.as_mut())
        {
            monitor.finish(self.system.cut().edge);
        }
        let mut reason = result.err();
        if let Some((step, at)) = timed
            && self.cut() == at
        {
            let stop = reason.get_or_insert_with(|| stopped(at, field.target));
            stop.stops
                .push(step_stop(&step, at, StopDetail::Step(step.unit)));
            stop.step_pending = false;
            if let Some(inspect) = &mut self.staging.inspect {
                inspect.obs.step = None;
            }
        }
        self.detach_idle_observer();
        reason.map_or(Ok(()), |mut reason| {
            for stop in &mut reason.stops {
                stop.location = match stop.detail {
                    StopDetail::Instruction { pc } => {
                        u16::try_from(pc).ok().map(|pc| self.debug_location(pc))
                    }
                    StopDetail::Step(_) => Some(self.current_location()),
                    _ => None,
                };
            }
            Err(reason)
        })
    }

    /// A step that finds no goal ends after a bounded number of fields.
    #[allow(clippy::similar_names)]
    fn expire_step(&mut self, field: FieldTarget, stop: &mut Option<StopReason>) {
        let Some(inspect) = &mut self.staging.inspect else {
            return;
        };
        let Some(step) = &mut inspect.obs.step else {
            return;
        };
        step.fields = step.fields.saturating_add(1);
        if step.fields < crate::debug::STEP_FIELDS {
            return;
        }
        let detail = StopDetail::StepLimit {
            unit: step.unit,
            fields: step.fields,
        };
        let expired = step_stop(step, field.target, detail);
        inspect.obs.step = None;
        let reason = stop.get_or_insert_with(|| stopped(field.target, field.target));
        reason.step_pending = false;
        reason.stops.push(expired);
        self.detach_idle_observer();
    }

    fn finish_field(&mut self, field: FieldTarget, video: bool) {
        let Some((_, prefix)) = self.staging.partial.take() else {
            return;
        };
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        writer.resume(prefix);
        let Some(captured) = self.system.a8_finish_field(field, writer) else {
            return;
        };
        if let Some(render) = self
            .staging
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.render.as_mut())
        {
            render.field_done();
        }
        self.capture.projected.clear();
        let info = crate::project(&captured, &mut self.capture.projected);
        self.capture.view = Some((info, captured.spans.len(), captured.codes.len()));
        self.field_info = Some(info);
        self.capture.pcm.complete &= self.capture.pcm.first + self.capture.pcm.frames.len() as u64
            == self.system.audio_position();
        self.digests = captured
            .digest()
            .zip(self.capture.pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if video {
            self.staging.picture.render(&captured, self.settings.crop);
        }
    }

    fn predict(&mut self) -> bool {
        let staging = &mut *self.staging;
        let Some(ahead) = &mut staging.ahead else {
            return false;
        };
        if self.system.save(&mut ahead.slot).is_err() {
            return false;
        }
        let result = (|| {
            for _ in 0..ahead.depth.get() {
                let field = self.system.a8_field_target()?;
                cheats::apply_ram(&mut self.system, &self.cheats).ok()?;
                let mut writer = av::FieldWriter::new(
                    &mut ahead.capture.lines,
                    &mut ahead.capture.spans,
                    &mut ahead.capture.codes,
                );
                let outcome = self.system.run_a8_with_output(
                    &mut Play,
                    field.target,
                    &mut staging.recovery,
                    &mut writer,
                );
                if outcome != top_core::RunOutcome::Reached(field.target) {
                    return None;
                }
                let captured = self.system.a8_finish_field(field, writer)?;
                if !captured.info.complete {
                    return None;
                }
                ahead.picture.render(&captured, self.settings.crop);
            }
            Some(())
        })();
        self.system
            .a8_discard_prediction(&mut ahead.slot)
            .expect("entry slot of private prediction");
        result.is_some()
    }

    /// Run to the next field cut or to an earlier exclusive target. Output
    /// accumulated before an early stop is published once on frame completion.
    pub fn run_frame_to<'frame>(
        &'frame mut self,
        limit: Option<Time>,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let (field, mut stop) = match self.run_to_cut(limit, ctl.phase) {
            Ok(completed) => completed,
            Err(reason) => return RunOutcome::Stopped(reason),
        };
        self.expire_step(field, &mut stop);
        self.finish_field(field, ctl.video);
        if ctl.audio && ctl.phase != ExecutionPhase::Speculative && self.capture.pcm.complete {
            out.audio.push(PcmBatch {
                first: self.capture.pcm.first,
                rate: ratio(u64::from(SAMPLE_RATE), 1),
                // Mute and solo replace host playback only.
                frames: self
                    .monitor()
                    .and_then(|monitor| {
                        monitor.remixed(self.capture.pcm.first, self.capture.pcm.frames.len())
                    })
                    .unwrap_or(&self.capture.pcm.frames),
            });
        }
        if ctl.video && ctl.phase != ExecutionPhase::Speculative {
            let frame = if ctl.phase == ExecutionPhase::Retained && self.predict() {
                self.staging
                    .ahead
                    .as_ref()
                    .and_then(|ahead| ahead.picture.frame(self.staging.identity.video))
                    .map(|frame| self.settings.shaped(frame))
            } else {
                self.retained_picture()
            };
            out.video = frame.map_or(VideoOut::None, VideoOut::Software);
        }
        stop.map_or(RunOutcome::FrameDone, |mut stop| {
            stop.field_finalized = true;
            RunOutcome::Stopped(stop)
        })
    }

    /// Advance one field without waiting for a host clock.
    ///
    /// # Errors
    /// Refuses unpaced execution in claims that require a paced host.
    pub fn run_unpaced_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> Result<RunOutcome, A8Refusal> {
        self.check_operation(A8Operation::Unpaced)?;
        Ok(self.run_frame_to(None, ctl, out))
    }

    fn run_to_cut(
        &mut self,
        limit: Option<Time>,
        phase: ExecutionPhase,
    ) -> Result<(FieldTarget, Option<StopReason>), StopReason> {
        let from = self.cut();
        let Some(mut field) = self.field_target() else {
            return Err(stopped(from, from));
        };
        if (phase == ExecutionPhase::Speculative
            && self.check_operation(A8Operation::Predict).is_err())
            || limit.is_some_and(|at| at.domain != from.domain || at.edge < from.edge)
            || (limit.is_some() && self.active_integrity_claim().is_some())
        {
            return Err(stopped(from, field.target));
        }
        loop {
            let target = limit
                .filter(|at| at.edge < field.target.edge)
                .unwrap_or(field.target);
            if self.replay_before(field, target)? {
                field = self
                    .field_target()
                    .ok_or_else(|| stopped(self.cut(), self.cut()))?;
                if limit.is_some() {
                    return Err(stopped(self.cut(), field.target));
                }
                continue;
            }
            let mut stop = None;
            if target != self.cut()
                && let Err(mut reason) = self.play_to(field, target)
            {
                reason.field_target = field.target;
                if self.cut() != field.target {
                    return Err(reason);
                }
                stop = Some(reason);
            }
            return if target == field.target {
                Ok((field, stop))
            } else {
                Err(stopped(target, field.target))
            };
        }
    }
}

impl CoreSession for A8Session {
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
        let standard = self.staging.identity.video;
        let raster_standard = match standard {
            VideoStandard::Ntsc => av::VideoStandard::Ntsc,
            VideoStandard::Pal => av::VideoStandard::Pal,
        };
        let (width, height, aspect) = present::geometry(self.settings.crop, raster_standard);
        let aspect = if self.settings.square_pixels {
            ratio(u64::from(width), u64::from(height))
        } else {
            aspect
        };
        let (max_width, max_height, _) = present::geometry(A8Crop::FullRaster, raster_standard);
        AvInfo {
            width,
            height,
            aspect,
            max_width,
            max_height,
            fps: ratio(standard.ticks_per_second(), standard.field_ticks()),
            sample_rate: ratio(u64::from(SAMPLE_RATE), 1),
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
        Some(&[])
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.admit_debug().is_ok().then_some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
    fn push_event(&mut self, mut event: HostEvent) -> Result<(), EventError> {
        // Presentation options never reach the machine or a recording.
        if let HostEventKind::Option { key, value } = &event.kind
            && let Some(result) = self.set_live_option(key, value)
        {
            return result;
        }
        // The machine and a recording get the aim without the crop.
        if let HostEventKind::Gun { input, .. } = &mut event.kind {
            input.x = input
                .x
                .saturating_add(controls::gun_crop(self.settings.crop));
        }
        let cut = self.cut();
        let at = event.at.unwrap_or(cut);
        self.push_events(&[event])
            .map_err(|error| error.host(cut, at))
    }
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }
    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.run_frame_to(None, ctl, out)
    }
    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&self.save_bytes(ctx)?)?;
        Ok(StateToken::Unmanaged)
    }
    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)
    }
    fn release_state(&mut self, _: StateToken) {}
    fn integrity(&self) -> IntegrityReport {
        let identity = self.boot_identity();
        let enhancements = if self.integrity_gate.outside_writes != 0
            || identity.firmware_origin == A8FirmwareOrigin::Open
        {
            vec![top_host_api::EnhancementClass::MachineAltering]
        } else {
            vec![]
        };
        IntegrityReport {
            enhancements,
            options: vec![
                (
                    "firmware".into(),
                    alloc::format!("{:?}", identity.firmware_origin),
                ),
                (
                    "power_on_seed".into(),
                    alloc::format!("{:?} ({:016x})", identity.seed, identity.seed.value()),
                ),
            ],
            ..IntegrityReport::default()
        }
    }
}

impl MemoryMap for A8Session {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }
    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

impl PortSet for A8Session {
    fn keys(&self, path: top_host_api::DevicePath) -> Option<&'static top_host_api::DeviceKeys> {
        (path == top_host_api::DevicePath::CONSOLE && self.keyboard_connected())
            .then_some(&KEYBOARD)
    }

    fn key_state(&self, path: top_host_api::DevicePath) -> Option<top_host_api::KeySet> {
        self.keys(path)?;
        Some(keys::state(self))
    }

    fn controls(
        &self,
        path: top_host_api::DevicePath,
    ) -> Option<&'static top_host_api::DeviceControls> {
        controls::declaration(self, path)
    }

    fn device_state(&self, path: top_host_api::DevicePath) -> Option<top_host_api::DeviceInput> {
        controls::state(self, path)
    }

    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.staging.ports } else { &[] }
    }
    fn device(&self, port: u32) -> Option<u32> {
        let index = usize::try_from(port).ok()?;
        let kind = self.system.a8_port(index)?;
        Some(kind as u32)
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let port = u8::try_from(port)
            .ok()
            .filter(|&port| port < 2)
            .ok_or(ControlError::Invalid)?;
        let device = match device {
            0 => a8::Controller::Empty,
            1 => a8::Controller::Joystick,
            2 => a8::Controller::Paddles,
            3 => a8::Controller::LightGun,
            _ => return Err(ControlError::Invalid),
        };
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Atari8Bit(a8::Input::Attach { port, device }),
        })
        .map_err(|error| match error {
            EventError::Refused => ControlError::Refused,
            _ => ControlError::Invalid,
        })
    }
}

fn step_stop(step: &PendingStep, at: Time, detail: StopDetail) -> DebugStop {
    DebugStop {
        source: debug::SALLY,
        at,
        occurrence: 0,
        rule_id: step.id,
        pending: false,
        detail,
        location: None,
        activity: None,
    }
}

fn arena() -> Capture {
    Capture::with_capacity(313, 626, 313 * 228)
}

fn pcm_index(cut: Time, video: VideoStandard) -> u64 {
    let count = (u128::from(cut.edge) * u128::from(SAMPLE_RATE))
        .div_ceil(u128::from(video.ticks_per_second()));
    u64::try_from(count).unwrap_or_default()
}

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

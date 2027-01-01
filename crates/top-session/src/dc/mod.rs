// SPDX-License-Identifier: MPL-2.0
//! Dreamcast host session: one field at a time, a controller in any port, the
//! power switch, the contents of the flash ROM and state files at a cut
//! (ADR-0060).
//!
//! A program can change the display mode inside a field, and the end of the
//! field moves with it. A frame is therefore a run that ends at the first core
//! clock after the end of a field, and the time it takes is not fixed.
//!
//! The renderer works with the floating-point unit of the host, so the machine
//! runs under [`FloatMode`] (ADR-0068 §2.3). The caller of
//! [`DcSession::boot`] says who runs the render jobs (§3.1).
//!
//! The set of discs is that of the title. The lid of the drive opens and closes
//! at a cut, and a disc can be changed while it is open.
//!
//! [`DcSession::set_play`] switches the block engine on (the player's Balanced
//! profile). It is a Proved path, so states, films and digests are the same
//! with it on or off, and the reference loop still runs under a breakpoint, a
//! step or a trace. What it caches is not part of the machine, and is dropped
//! whenever something other than a block pass can have changed the machine.
//!
//! [`DcSession::set_renderer`] gives Balanced a renderer of the host, such as one
//! on a graphics device. The session owns it and lends it to the block runs. The
//! run waits in `STARTRENDER` until the frame is stored, with the bytes that the
//! software renderer gives (ADR-0096), so states, films and digests stay the
//! same again. The reference loop draws in software.
//!
//! [`DcSession::set_internal_resolution`] shows more detail with that renderer:
//! a square of pixels for each native one. It changes the picture on the screen
//! and nothing else (`detail.rs`), and [`CoreSession::integrity`] reports it.
//!
//! [`DcSession::set_native_blocks`] gives Balanced a backend of the host that
//! runs cached SH-4 blocks as host code (ADR-0095 §7). The block engine owns it
//! and frees its code with the blocks: after a load, a rewind, a run-ahead, the
//! power switch, the lid or a memory unit nothing of it is left. A host that
//! cannot make one gives the reason instead, and the cached interpreter runs
//! every block. [`DcSession::native_blocks`] says which of the two happens, and
//! the reason of a backend that was lost later. The debugger has it as
//! `DcProbeExt::dc_native` and `run.status` shows it over MCP, but no page does
//! yet.
//!
//! [`DcSession::boot_with_vmus`] also fits memory units in the controllers.
//! Their panels and speakers go to [`CoreSession::aux`] (ADR-0078 step 2).
//! [`CoreSession::probe`] offers passive memory, register, FPU bank, TLB and
//! instruction views for both processors, SH-4 breakpoints and stepping, AICA,
//! display list, texture and palette inspection, plus optional execution traces
//! and Maple and GD-ROM logs.

use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::{fmt, num::NonZeroU64};

use top_core::{
    Play, Slot, System, WithWorkers, av,
    dc::{
        Broadcast, Cable, ConsoleProfile, Dc, DcBlockRunner, DcExt, DiscSet, FrameRenderer,
        LidAction, Machine, NativeBlocks, NativeStatus, OTHER_VMU, PowerOnError, Setup,
        run::{RunSinks, TrafficLog},
    },
    work::Workers,
};
use top_host_api::{
    AuxTap, AvInfo, ControlError, CoreInfo, CoreSession, DcNativeState, DcNativeView,
    EnhancementClass, EventError, ExecutionIdentity, ExecutionPhase, ExecutionProfile,
    ExecutionReport, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap,
    Level, MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet,
    PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory, FillProfile, PowerOn};
use top_time::{DcTimebase, civil::CivilTime};

use crate::{
    AuxBank, FloatMode, FrameDigests, Pcm, WrongFloatMode,
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, cd_outcome, stopped},
};

mod debug;
mod detail;
mod input;
mod present;
mod renderer;
mod saves;
pub use saves::{Battery, CLOCK_PART_LEN, FLASH, memory_unit, pack_unit_image};
#[cfg(test)]
mod tests;
mod vmu;

pub use input::{CONTROLLER, CONTROLS, EMPTY, VMU, VMU_CONTROLS};
use present::{ASPECT, MAX_HEIGHT, MAX_WIDTH, Picture, Screen};
use renderer::HostRenderer;
pub use renderer::{DrawnBy, RendererCounts};
pub use vmu::VmuConfig;

/// The option that [`CoreSession::integrity`] reports when the screen shows
/// more pixels than the console draws.
pub const INTERNAL_RESOLUTION_KEY: &str = "dc.internal_resolution";

const MAGIC: &[u8; 8] = b"TOPDC\0\0\x01";
/// More 48 kHz frames than a field of a usual mode has.
const PCM_FRAMES: usize = 1_200;

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

const PCM_RATE: Ratio = ratio(SAMPLE_RATE as u64, 1);

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// Why no session started.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootError {
    Machine(PowerOnError),
    FloatMode(WrongFloatMode),
    /// Invalid or conflicting memory unit at this controller socket.
    Vmu(top_host_api::DevicePath),
}

impl fmt::Display for BootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Machine(PowerOnError::Build(error)) => error.fmt(f),
            Self::Machine(PowerOnError::State(error)) => {
                write!(f, "the state layout is not usable: {error:?}")
            }
            Self::FloatMode(error) => error.fmt(f),
            Self::Vmu(path) => write!(f, "invalid memory unit configuration at {path:?}"),
        }
    }
}

impl core::error::Error for BootError {}

/// A running console.
pub struct DcSession {
    system: System<Dc>,
    media: saves::Media,
    recovery: Box<Slot<Machine>>,
    traffic: TrafficLog,
    instance: NonZeroU64,
    floats: FloatMode,
    workers: &'static dyn Workers,
    /// Absent in Accurate.
    blocks: Option<Box<DcBlockRunner>>,
    /// Why the host has no backend for host code, if it was asked for one.
    native_refused: Option<String>,
    /// Absent when the software draws because the player chose it.
    renderer: Option<HostRenderer>,
    /// Fields in a second of the usual mode for the cable.
    refresh: Ratio,
    picture: Picture,
    partial: Option<(Time, av::FieldPrefix)>,
    screen: Screen,
    debugger: debug::Debugger,
    aux: AuxBank,
    pcm: Pcm,
    digests: Option<FrameDigests>,
    devices: Vec<PortDevice>,
    socket_devices: Vec<PortDevice>,
    info: CoreInfo,
}

/// Fields in a second: 525 lines of 858 clocks at 27 MHz, two fields of them
/// at 13.5 MHz, or two fields of 625 lines of 864 clocks at 13.5 MHz.
const fn refresh(broadcast: Broadcast, cable: Cable) -> Ratio {
    let clocks = match (cable, broadcast) {
        (Cable::Vga, _) | (_, Broadcast::Ntsc | Broadcast::PalM) => 525 * 858,
        (_, Broadcast::Pal | Broadcast::PalN) => 625 * 864,
    };
    ratio(
        DcTimebase::TICKS_PER_SECOND,
        clocks * DcTimebase::VIDEO_CLOCK,
    )
}

impl DcSession {
    /// Powers a console on with a controller in the first port. The caller has
    /// identified the boot ROM. `workers` draws; no byte depends on it.
    ///
    /// # Errors
    /// Refuses a ROM of another size and a thread with a changed
    /// floating-point mode.
    pub fn boot(
        setup: Setup,
        instance: NonZeroU64,
        workers: &'static dyn Workers,
    ) -> Result<Self, BootError> {
        Self::boot_inner(setup, instance, workers, None)
    }

    fn boot_inner(
        setup: Setup,
        instance: NonZeroU64,
        workers: &'static dyn Workers,
        clock: Option<top_core::dc::BatteryClock>,
    ) -> Result<Self, BootError> {
        let floats = FloatMode::new().map_err(BootError::FloatMode)?;
        let refresh = refresh(setup.profile.broadcast, setup.profile.cable);
        let system = match clock {
            Some(clock) => Dc::power_on_with_clock(setup, instance, clock),
            None => Dc::power_on(setup, instance),
        }
        .map_err(BootError::Machine)?;
        let mut session = Self {
            media: saves::Media::default(),
            recovery: Box::new(system.slot()),
            traffic: TrafficLog::default(),
            system,
            instance,
            floats,
            workers,
            blocks: None,
            native_refused: None,
            renderer: None,
            refresh,
            picture: Picture::new(),
            partial: None,
            screen: Screen::new(),
            debugger: debug::Debugger::default(),
            aux: AuxBank::new(),
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(PCM_FRAMES),
                complete: true,
            },
            digests: None,
            devices: input::devices(CONTROLLER, "Dreamcast controller"),
            socket_devices: input::devices(VMU, "Visual Memory Unit"),
            info: CoreInfo {
                name: "TopEmu Dreamcast".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Dreamcast".into()],
                content_types: Vec::new(),
            },
        };
        // The console was just built, so nothing refuses it.
        let _ = session.set_device(0, CONTROLLER);
        Ok(session)
    }

    /// Like [`Self::boot`], also fitting a controller in each port named
    /// by `units`. Those controllers stay plugged in for the launch.
    ///
    /// # Errors
    /// As for [`Self::boot`]. Also refuses an invalid socket, repeated socket
    /// or unit, zero tag, or incorrectly sized flash image.
    pub fn boot_with_vmus(
        setup: Setup,
        instance: NonZeroU64,
        workers: &'static dyn Workers,
        units: &[VmuConfig<'_>],
    ) -> Result<Self, BootError> {
        let mut session = Self::boot(setup, instance, workers)?;
        session.fit_vmus(units, |_| None)?;
        Ok(session)
    }

    /// Starts with the store's images and resolved clocks. A fixed date has
    /// no UTC base and will never overwrite a saved clock.
    ///
    /// # Errors
    /// As for [`Self::boot_with_vmus`].
    pub fn boot_saved(
        setup: Setup,
        instance: NonZeroU64,
        workers: &'static dyn Workers,
        clock: Option<top_core::dc::BatteryClock>,
        units: &[VmuConfig<'_>],
        calendars: impl Fn(top_host_api::DevicePath) -> Option<Battery>,
        utc: Option<u64>,
    ) -> Result<Self, BootError> {
        let mut session = Self::boot_inner(setup, instance, workers, clock)?;
        session.fit_vmus(units, calendars)?;
        session.register_media(units, utc)?;
        Ok(session)
    }

    /// Powers a console on with zero-filled power-on memory and generated flash.
    ///
    /// # Errors
    /// Refuses a ROM of another size and a thread with a changed
    /// floating-point mode.
    pub fn boot_console(
        profile: ConsoleProfile,
        boot: Box<[u8]>,
        discs: DiscSet,
        date: CivilTime,
        instance: NonZeroU64,
        workers: &'static dyn Workers,
    ) -> Result<Self, BootError> {
        Self::boot(
            Setup {
                profile,
                boot,
                flash: None,
                discs,
                date,
                power: PowerOn {
                    seed: 0,
                    profile: FillProfile::Zeros,
                },
            },
            instance,
            workers,
        )
    }

    /// Selects Balanced or Accurate. The two run the same machine at a
    /// different cost, so this can change at any cut. The block engine starts
    /// empty and without host code.
    pub fn set_play(&mut self, on: bool) {
        self.blocks = on.then(Box::default);
        // Accurate shows native pixels.
        if let Some(renderer) = &self.renderer {
            renderer.free();
        }
        self.native_refused = None;
    }

    /// Runs the blocks of Balanced as host code with `backend`, or with the
    /// interpreter for the reason that the host gives. The machine is the same,
    /// so this can change at any cut. In Accurate there are no blocks, and the
    /// backend is dropped. It works on the thread that runs the session.
    pub fn set_native_blocks(&mut self, backend: Result<Box<dyn NativeBlocks>, String>) {
        let Some(blocks) = &mut self.blocks else {
            return;
        };
        let (backend, refused) = match backend {
            Ok(backend) => (Some(backend), None),
            Err(reason) => (None, Some(reason)),
        };
        blocks.set_native_blocks(backend);
        self.native_refused = refused;
    }

    /// How blocks run as host code. `None` in Accurate and when the host set
    /// nothing: the interpreter runs every block then.
    #[must_use]
    pub fn native_blocks(&self) -> Option<DcNativeView> {
        let engine = self.blocks.as_ref()?.engine();
        let state = match (&self.native_refused, engine.native_status()) {
            (Some(reason), _) => DcNativeState::Refused(reason.clone()),
            (None, NativeStatus::Active) => DcNativeState::Active,
            (None, NativeStatus::Failed(failure)) => DcNativeState::Failed(failure.0.into()),
            (None, NativeStatus::Absent | NativeStatus::Off) => return None,
        };
        let counts = engine.native_stats();
        let blocks = engine.stats();
        Some(DcNativeView {
            state,
            compiled: counts.compiled,
            refused: counts.refused,
            runs: counts.runs,
            native_instructions: counts.instructions,
            block_instructions: blocks.block_instructions,
            exact_instructions: blocks.exact_instructions,
            idle_instructions: blocks.idle_instructions,
            released: counts.released,
            clears: counts.clears,
        })
    }

    /// The block engine of Balanced.
    #[must_use]
    pub fn blocks(&self) -> Option<&DcBlockRunner> {
        self.blocks.as_deref()
    }

    /// Draws the frames of Balanced with `device`, or in software for the
    /// reason that the host gives. The bytes are the same, so this can change at
    /// any cut. The renderer stays on this thread. It starts at the native
    /// resolution.
    pub fn set_renderer(&mut self, device: Result<Box<dyn FrameRenderer>, String>) {
        self.renderer = Some(HostRenderer::new(device));
    }

    /// Shows `scale` by `scale` pixels for each one of the console, when the
    /// renderer of [`Self::set_renderer`] draws. The machine is the same at any
    /// scale, so this can change at any cut. It does nothing without a renderer.
    /// A scale above [`MAX_SCALE`](top_core::dc::MAX_SCALE) is lowered to it.
    pub fn set_internal_resolution(&mut self, scale: u32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.set_scale(scale, self.workers);
        }
    }

    /// The scale of the picture now: 1 when the software draws.
    #[must_use]
    pub fn internal_resolution(&self) -> u32 {
        self.lent().map_or(1, HostRenderer::scale)
    }

    /// What draws now. `None` in Accurate and when the host set no renderer:
    /// the software draws then.
    #[must_use]
    pub fn renderer(&self) -> Option<DrawnBy> {
        self.lent().map(HostRenderer::drawn_by)
    }

    #[must_use]
    pub fn renderer_counts(&self) -> Option<RendererCounts> {
        self.lent().map(HostRenderer::counts)
    }

    /// [`Self::renderer`], once after it was set and once after it was lost.
    pub fn take_renderer_news(&mut self) -> Option<DrawnBy> {
        self.lent().and_then(HostRenderer::take_news)
    }

    fn lent(&self) -> Option<&HostRenderer> {
        self.renderer.as_ref().filter(|_| self.blocks.is_some())
    }

    /// The detail of the picture does not follow the machine to another
    /// timeline.
    fn forget_detail(&self) {
        if let Some(renderer) = &self.renderer {
            renderer.forget();
        }
    }

    /// Cached blocks do not outlive a change that did not come from a run.
    fn drop_blocks(&mut self) {
        if let Some(blocks) = &mut self.blocks {
            blocks.clear();
        }
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        const RATE: NonZeroU64 = NonZeroU64::new(DcTimebase::TICKS_PER_SECOND).unwrap();
        RATE
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn system(&self) -> &System<Dc> {
        &self.system
    }

    /// The contents of the flash ROM at the cut: the settings of the console.
    #[must_use]
    pub fn flash(&self) -> &[u8] {
        self.system.machine().flash()
    }

    /// Digests of the last field, if it was complete.
    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// The last picture of the present timeline.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.screen.frame()
    }

    /// Runs to the end of the present field, or pauses at an armed SH-4
    /// debugger stop, and draws the completed field if it is to be shown.
    /// Returns `Ok(Some(stop))` when a stop occurred after the field completed
    /// (with `stop.field_finalized == true`), or `Err(stop)` for a mid-field
    /// stop or fault.
    fn run_field(&mut self, show: bool, debug: bool) -> Result<Option<StopReason>, StopReason> {
        self.digests = None;
        let pcm = &mut self.pcm;
        let mut writer = self.picture.begin();
        let mut resume_target = if let Some((target, prefix)) = self.partial.take() {
            writer.resume(prefix);
            Some(target)
        } else {
            pcm.first = self.system.dc_audio_position();
            pcm.frames.clear();
            pcm.complete = true;
            None
        };
        let (system, recovery, debugger) =
            (&mut self.system, &mut self.recovery, &mut self.debugger);
        let host = self.renderer.as_ref().filter(|_| self.blocks.is_some());
        let mut blocks = self.blocks.as_deref_mut();
        let renderer = host.map(|it| it as &dyn FrameRenderer);
        let mut exec = WithWorkers {
            exec: Play,
            workers: self.workers,
        };
        let collect = show && !self.aux.surfaces().is_empty();
        let record = show && self.traffic.history.enabled();
        let audio = self.aux.audio_buffer();
        let (mark, before) = (audio.mark(), system.dc_fields_completed());
        let (mut hit, mut stop_target) = (false, system.cut());
        let result = self.floats.run(system.cut(), || {
            while system.dc_fields_completed() == before {
                let cut = system.cut();
                let Some(target) = resume_target
                    .take()
                    .filter(|target| target.edge > cut.edge)
                    .or_else(|| system.dc_field_candidate())
                else {
                    return Err(stopped(cut, cut));
                };
                let mut sink = av::AvSink {
                    video: &mut writer,
                    audio: &mut *pcm,
                };
                let sinks = RunSinks {
                    frame: &mut sink,
                    aux: collect.then_some(&mut *audio),
                    traffic: record.then_some(&mut self.traffic),
                };
                hit = false;
                let outcome = if debug && debugger.armed() {
                    system.run_dc_debug(&mut exec, target, recovery, sinks, &mut |machine| {
                        hit = debugger.matches(machine);
                        hit
                    })
                } else if let Some(blocks) = blocks.as_deref_mut() {
                    system.run_dc_blocks(&mut exec, target, recovery, sinks, blocks, renderer)
                } else {
                    system.run_dc_with_sinks(&mut exec, target, recovery, sinks)
                };
                let expected = match outcome {
                    top_core::RunOutcome::Reached(at) if hit => at,
                    _ => target,
                };
                if let Err(reason) =
                    cd_outcome(outcome, system.cut(), expected, av::SourceId::DcHolly as u8)
                {
                    if debug {
                        debugger.cancel_step();
                    }
                    return Err(reason);
                }
                if hit {
                    stop_target = target;
                    return Ok(());
                }
            }
            Ok(())
        });
        // A media stop can retain a valid prefix, including speaker samples.
        // A failed floating-point check disqualifies the entire pass.
        if !self.floats.usable() {
            audio.resume(mark);
            self.traffic.history.clear();
            self.debugger.cancel_step();
        } else if collect {
            vmu::publish(system, &mut self.aux);
        } else if !show {
            self.aux.invalidate_all();
        }
        result?;
        let mut stop = None;
        if hit {
            let reason = self.debugger.finish(self.system.machine(), stop_target);
            if self.system.dc_fields_completed() == before {
                self.partial = Some((stop_target, writer.prefix()));
                return Err(reason);
            }
            stop = Some(reason);
        }
        let screen = show.then_some((&mut self.screen, host));
        self.digests = finish_field(&self.system, writer, &mut self.pcm, screen)?;
        if let Some(reason) = &mut stop {
            reason.field_finalized = true;
        }
        Ok(stop)
    }

    /// Forgets what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.floats.restored();
        self.drop_blocks();
        self.forget_detail();
        self.partial = None;
        self.debugger.after_restore();
        self.traffic.history.clear();
        self.screen.clear();
        self.digests = None;
        self.aux.audio_buffer().clear();
        vmu::publish(&mut self.system, &mut self.aux);
    }

    /// Encodes the machine for a file.
    ///
    /// # Errors
    /// Refuses contexts other than a file or this build, and a machine that
    /// ran under a wrong floating-point mode.
    pub fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        check_context(context)?;
        if !self.floats.usable() {
            return Err(StateError::Refused);
        }
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .dc_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .dc_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
            .map_err(file_error)?;
        bytes.truncate(MAGIC.len() + len);
        Ok(bytes)
    }

    /// Replaces the machine with a saved one of the same launch. The machine
    /// is left alone if the state is refused.
    ///
    /// # Errors
    /// Refuses foreign or damaged states and unsupported contexts.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        check_context(context)?;
        let bytes = bytes.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        if file::image_epoch(bytes).map_err(file_error)? != self.system.behaviour_epoch() {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .dc_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        if let Err(error) = self
            .system
            .dc_load_file(bytes, &mut scratch, &mut directory)
        {
            if error == file::Error::Scalar(top_state::StateError::IncompatibleOption(OTHER_VMU)) {
                let vmus = scratch.scalars().vmus();
                self.media.set.same_units(saves::all_sockets().map(|path| {
                    let port = path.port as usize;
                    let slot = usize::from(path.sockets[0] - 1);
                    (memory_unit(path), vmus[port][slot])
                }))?;
            }
            return Err(file_error(error));
        }
        self.media
            .restored(self.system.machine(), self.cut(), context);
        self.after_restore();
        Ok(())
    }

    /// Hash of the machine at its cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn state_hash(&mut self) -> Result<top_state::StateHash, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }
}

fn finish_field(
    system: &System<Dc>,
    writer: av::FieldWriter<'_>,
    pcm: &mut Pcm,
    screen: Option<(&mut Screen, Option<&HostRenderer>)>,
) -> Result<Option<FrameDigests>, StopReason> {
    let Some(field) = system.dc_finish_field(writer) else {
        let cut = system.cut();
        return Err(stopped(cut, cut));
    };
    let heard = pcm.first + pcm.frames.len() as u64;
    pcm.complete &= heard == system.dc_audio_position();
    let digests = field
        .info
        .complete
        .then(|| field.digest())
        .flatten()
        .zip(pcm.digest())
        .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
    // Every shown field is drawn, even if the host skips it: the next one
    // may hold only the other lines.
    if let Some((screen, host)) = screen {
        let detail = host.and_then(HostRenderer::detail);
        screen.show(&field, detail.as_deref());
    }
    Ok(digests)
}

const fn check_context(context: StateContext) -> Result<(), StateError> {
    match context {
        StateContext::File | StateContext::SameBinary | StateContext::SameInstance => Ok(()),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

const fn event_error(error: ControlError) -> EventError {
    match error {
        ControlError::Unsupported | ControlError::Invalid => EventError::Unsupported,
        ControlError::Refused => EventError::Refused,
    }
}

impl CoreSession for DcSession {
    /// Balanced has only Proved paths, so it keeps the identity of Accurate
    /// (ADR-0076 §3).
    fn execution(&self) -> Option<ExecutionReport> {
        Some(ExecutionReport {
            selected: if self.blocks.is_some() {
                ExecutionProfile::Play
            } else {
                ExecutionProfile::Exact
            },
            identity: ExecutionIdentity::Exact,
        })
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &CAPS
    }

    fn av_info(&self) -> AvInfo {
        let (width, height) = self.screen.size();
        let scale = self.internal_resolution();
        AvInfo {
            width,
            height,
            // The last picture stays until the next field, also after a change
            // to a lower scale.
            max_width: (MAX_WIDTH * scale).max(width),
            max_height: (MAX_HEIGHT * scale).max(height),
            aspect: ASPECT,
            fps: self.refresh,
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
        Some(self)
    }

    fn aux(&mut self) -> Option<&mut dyn AuxTap> {
        if self.aux.surfaces().is_empty() {
            None
        } else {
            Some(&mut self.aux)
        }
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    /// Input acts at the cut; the machine takes no later timestamp.
    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if let HostEventKind::Device { path, input } = event.kind {
            return self.device_event(event.at, path, &input);
        }
        let cut = self.cut();
        match event.at {
            Some(at) if at.domain != cut.domain => return Err(EventError::Unsupported),
            Some(at) if at.edge < cut.edge => return Err(EventError::Past),
            Some(at) if at.edge > cut.edge => return Err(EventError::Unsupported),
            _ => {}
        }
        match event.kind {
            HostEventKind::Reset(kind) => self.reset(kind),
            HostEventKind::Insert {
                path,
                device: VMU,
                medium,
                image,
                protected: false,
                away,
            } => self.insert_vmu(path, medium, &image, away),
            HostEventKind::Attach {
                path,
                device: EMPTY,
            } => self.take_vmu(path),
            HostEventKind::DiscEjected(ejected) => self.set_ejected(ejected).map_err(event_error),
            HostEventKind::DiscIndex(index) => self.set_image_index(index).map_err(event_error),
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let shown = ctl.phase != ExecutionPhase::Speculative;
        let debug = ctl.phase == ExecutionPhase::Retained;
        // Not when it goes on after a stop of the debugger.
        if self.partial.is_none()
            && let Some(renderer) = self.lent()
        {
            renderer.begin_field(shown);
        }
        let stop = match self.run_field(shown, debug) {
            Ok(stop) => stop,
            Err(stop) => return RunOutcome::Stopped(stop),
        };
        if ctl.phase == ExecutionPhase::Retained {
            self.media.confirm(self.system.machine(), self.cut().edge);
        }
        if ctl.audio && shown && self.pcm.complete {
            out.audio.push(PcmBatch {
                first: self.pcm.first,
                rate: PCM_RATE,
                frames: &self.pcm.frames,
            });
        }
        out.video = self
            .retained_picture()
            .map_or(VideoOut::None, VideoOut::Software);
        stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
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

    /// The console has no reset button, only a switch.
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        match kind {
            ResetKind::Soft => Err(EventError::Unsupported),
            ResetKind::PowerOn => {
                let ticks = self.cut().edge;
                self.system = Dc::power_cycle(&self.system, self.instance)
                    .map_err(|_| EventError::Refused)?;
                self.media.restart(ticks);
                *self.recovery = self.system.slot();
                self.after_restore();
                Ok(())
            }
        }
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport::default();
        let scale = self.internal_resolution();
        if scale > 1 {
            let value = format!("{scale}x");
            report.options.push((INTERNAL_RESOLUTION_KEY.into(), value));
            report
                .enhancements
                .push(EnhancementClass::InformedPresentation);
        }
        report
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.floats.usable().then_some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl DcSession {
    fn move_lid(&mut self, action: LidAction) -> Result<(), ControlError> {
        self.drop_blocks();
        self.system
            .dc_move_lid(action)
            .ok()
            .and_then(Result::ok)
            .ok_or(ControlError::Refused)
    }
}

impl MediaControl for DcSession {
    fn ejected(&self) -> bool {
        self.system.machine().lid().0
    }

    fn image_count(&self) -> u32 {
        u32::try_from(self.system.machine().disc_count()).unwrap_or(u32::MAX)
    }

    fn image_index(&self) -> u32 {
        self.system.machine().lid().1.map_or(0, u32::from)
    }

    fn set_ejected(&mut self, ejected: bool) -> Result<(), ControlError> {
        self.move_lid(if ejected {
            LidAction::Open
        } else {
            LidAction::Close
        })
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        let disc = u8::try_from(index)
            .ok()
            .filter(|_| index < self.image_count())
            .ok_or(ControlError::Invalid)?;
        if self.system.machine().lid().1 == Some(disc) {
            return Ok(());
        }
        self.move_lid(LidAction::Insert(disc))
    }
}

/// The session has no options yet.
impl OptionSet for DcSession {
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

impl MemoryMap for DcSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

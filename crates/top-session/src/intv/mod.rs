// SPDX-License-Identifier: MPL-2.0
//! Intellivision host session: one field per frame, hand controllers,
//! optional ECS keyboards and state files at a cut (ADR-0045, ADR-0050).
//!
//! The first field after power-on is short, because a field ends below the
//! picture and the console starts at the interrupt (`top-machine-intv` note
//! 9). It counts as incomplete.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU16, NonZeroU64};

use top_core::{
    Slot, System, av,
    intv::{
        BoardProfile, FIELD_LINES, FieldTarget, Firmware, Intellivision, IntellivisionExt,
        LINE_CODES, Machine, Model, PowerOnError, SYSTEM_SIZE, VideoStandard, first_raster,
    },
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EnhancementClass, EventError, ExecutionPhase, FrameOutputs,
    FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryMap,
    OptionCategory, OptionDef, OptionSet, OptionValue, PcmBatch, PortDevice, PortSet, Probe, Ratio,
    ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink,
    StateSource, StateToken, StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory};

use crate::{
    Capture, FrameDigests, Surface,
    save_set::{Lineage, SaveSet},
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, stopped},
    video::STIC_NTSC,
};

mod cheats;
mod debug;
mod ecs_keys;
mod input;
mod keys;
mod saves;
mod sound_view;
mod speech_view;
mod stic_view;
#[cfg(test)]
mod tests;

pub use ecs_keys::{COMPUTER_KEYS, MUSIC_KEYS};
pub use input::{DISC_POSITIONS, HAND, INTV_COMPUTER, INTV_HAND, INTV_MUSIC};
pub use keys::KEYS;
pub use saves::{JLP_FLASH_SAVE, SAVES};
pub use top_core::intv::Units;

const MAGIC: &[u8; 8] = b"TOPINTV\x01";
/// Room for a line in the surface, which allots a pixel for every 6 units.
#[allow(clippy::cast_possible_truncation)] // 1,134.
const LINE_ROOM: NonZeroU16 = NonZeroU16::new(6 * LINE_CODES as u16).unwrap();
const PCM_RATE: Ratio = Ratio {
    numerator: SAMPLE_RATE as u64,
    denominator: NonZeroU64::MIN,
};
/// Shape of the 189 by 240 pixels. On NTSC a pixel is one period of the colour
/// subcarrier wide (12/7 of its height). PAL keeps the same presentation aspect
/// pending hardware measurements (U-4305, U-4318).
const ASPECT: Ratio = Ratio {
    numerator: 27,
    denominator: NonZeroU64::new(20).unwrap(),
};

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// The console that runs the cartridge. A game reads it when it starts.
pub const INTV_MODEL_KEY: &str = "intv_model";
/// Whether the speech module is plugged in at power-on.
pub const INTV_VOICE_KEY: &str = "intv_voice";
/// Which boot firmware the console starts with.
pub const INTV_FIRMWARE_KEY: &str = "intv_firmware";
/// The value of [`INTV_FIRMWARE_KEY`] that asks for this project's own boot
/// firmware. The other value, `auto`, prefers the original ROMs.
pub const INTV_FIRMWARE_OPEN: &str = "open";

/// The models a player can choose, with their setting value and name.
const MODELS: [(Model, &str, &str); 3] = [
    (Model::MasterComponent, "intellivision", "Intellivision"),
    (Model::Sears, "sears", "Sears Super Video Arcade"),
    (
        Model::IntellivisionII,
        "intellivision_2",
        "Intellivision II",
    ),
];

/// The model a setting names.
#[must_use]
pub fn model_from_key(key: &str) -> Option<Model> {
    MODELS
        .into_iter()
        .find_map(|(model, own, _)| (own == key).then_some(model))
}

/// The name of a model.
#[must_use]
pub fn model_label(model: Model) -> &'static str {
    MODELS
        .into_iter()
        .find_map(|(own, _, label)| (own == model).then_some(label))
        .unwrap_or_default()
}

/// The options of this console, with labels in English.
#[must_use]
pub fn intv_option_schema() -> Vec<OptionDef> {
    let value = |key: &str, label: &str| OptionValue {
        key: key.into(),
        label: label.into(),
    };
    vec![
        OptionDef {
            key: INTV_MODEL_KEY.into(),
            label: "Console".into(),
            description: "Each console needs its own Executive ROM.".into(),
            category: None,
            values: MODELS.map(|(_, key, label)| value(key, label)).into(),
            default: MODELS[0].1.into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: INTV_VOICE_KEY.into(),
            label: "Intellivoice".into(),
            description: "Plug in the speech module. Add its speech ROM in Settings → BIOS.".into(),
            category: None,
            values: vec![value("off", "Off"), value("on", "On")],
            default: "off".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: INTV_FIRMWARE_KEY.into(),
            label: "Boot firmware".into(),
            description: "TopEmu's open boot firmware can start homebrew that does not use the original ROMs. By default it only stands in when they are missing. Games of the original era need the original ROMs. Hardcore, Ranked and Verify are not available with the open firmware.".into(),
            category: None,
            values: vec![
                value("auto", "Original ROMs if present"),
                value(INTV_FIRMWARE_OPEN, "Always open"),
            ],
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::MachineAltering),
        },
    ]
}

/// Everything a console starts from. The console does nothing without its
/// firmware.
pub struct IntvBoot {
    pub profile: BoardProfile,
    pub firmware: Firmware,
    pub units: Units,
}

/// A running console.
pub struct IntvSession {
    system: System<Intellivision>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    capture: Capture,
    surface: Surface,
    /// Whether the surface holds a field of the present timeline.
    shown: bool,
    /// The field that a debugger stop interrupted, and its picture so far.
    partial: Option<(FieldTarget, av::FieldPrefix)>,
    debugger: debug::Debugger,
    cheats: top_cheats::Patches,
    gate: crate::IntegrityGate,
    /// This project's own boot firmware is in a socket.
    open_firmware: bool,
    /// Big-endian byte mirror of 16-bit system RAM for [`MemoryMap::view`].
    system_ram_view: Box<[u8; SYSTEM_SIZE * 2]>,
    digests: Option<FrameDigests>,
    saves: SaveSet,
    devices: [PortDevice; 3],
    options: Vec<OptionDef>,
    info: CoreInfo,
}

impl IntvSession {
    /// Power the console on.
    ///
    /// # Errors
    /// Refuses a profile that cannot run yet and firmware that is missing or
    /// of the wrong size.
    pub fn boot(boot: IntvBoot, instance: NonZeroU64) -> Result<Self, PowerOnError> {
        let IntvBoot {
            profile,
            firmware,
            units,
        } = boot;
        let open_firmware = firmware.is_open();
        let system = Intellivision::power_on_with_units(profile, firmware, units, instance)?;
        let video = profile.video;
        let pixel_ticks = match video {
            VideoStandard::Ntsc => 45,
            VideoStandard::Pal => 4,
        };
        let first = first_raster(video);
        let height = NonZeroU16::new(video.lines_per_frame()).unwrap_or(NonZeroU16::MIN);
        let mut surface = Surface::new(LINE_ROOM, height, ASPECT);
        surface.set_native_aperture(pixel_ticks, pixel_ticks * LINE_CODES);
        surface.start_grid(pixel_ticks);
        surface.set_rectangle(0..pixel_ticks * LINE_CODES, first..first + FIELD_LINES);
        let lines = usize::from(FIELD_LINES);
        let flash = system
            .machine()
            .board()
            .cartridge()
            .and_then(top_core::intv::Cartridge::flash);
        let saves = saves::set(flash);
        let mut session = Self {
            recovery: Box::new(system.slot()),
            system,
            instance,
            capture: Capture::with_capacity(lines, lines, lines * LINE_CODES),
            surface,
            shown: false,
            partial: None,
            debugger: debug::Debugger::default(),
            cheats: top_cheats::Patches::new(),
            gate: crate::IntegrityGate::default(),
            open_firmware,
            system_ram_view: Box::new([0; SYSTEM_SIZE * 2]),
            digests: None,
            saves,
            devices: input::devices(),
            options: intv_option_schema(),
            info: CoreInfo {
                name: "TopEmu Intellivision".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Intellivision".into()],
                content_types: vec!["int".into(), "bin".into(), "rom".into()],
            },
        };
        session.sync_system_ram();
        Ok(session)
    }

    pub(super) const fn video(&self) -> VideoStandard {
        self.system.machine().board().profile().video
    }

    const fn pixel_ticks(&self) -> usize {
        match self.video() {
            VideoStandard::Ntsc => 45,
            VideoStandard::Pal => 4,
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn ticks_per_second(&self) -> NonZeroU64 {
        match NonZeroU64::new(self.video().ticks_per_second()) {
            Some(hz) => hz,
            None => NonZeroU64::MIN,
        }
    }

    #[must_use]
    pub const fn system(&self) -> &System<Intellivision> {
        &self.system
    }

    /// Digests of the last field, if it was complete.
    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// The last picture of the present timeline.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        let (info, ..) = self.capture.view.as_ref().filter(|_| self.shown)?;
        Some(self.surface.frame(info))
    }

    /// The field that is open, or the next one.
    fn field_target(&self) -> Option<FieldTarget> {
        self.partial
            .map(|(field, _)| field)
            .or_else(|| self.system.intv_field_target())
    }

    /// Run to the next field boundary, or to an earlier stop of the debugger.
    /// A stop at the boundary itself is returned with a finished field. A
    /// field entered at a restored cut that is not a boundary comes out
    /// incomplete.
    fn run_field(&mut self) -> Result<Option<StopReason>, StopReason> {
        let from = self.cut();
        let open = self.partial.take();
        if open.is_none() {
            if self.apply_cheats().is_err() {
                return Err(stopped(from, from));
            }
            self.digests = None;
            self.capture.view = None;
            self.shown = false;
        }
        let field = open.map(|(field, _)| field);
        let Some(field) = field.or_else(|| self.system.intv_field_target()) else {
            return Err(stopped(from, from));
        };
        let pcm = &mut self.capture.pcm;
        if open.is_none() {
            pcm.first = self.system.intv_audio_position();
            pcm.frames.clear();
            pcm.complete = true;
        }
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        if let Some((_, prefix)) = open {
            writer.resume(prefix);
        }
        let result = debug::play(
            &mut self.system,
            &mut self.debugger,
            &field,
            &mut self.recovery,
            &mut writer,
            pcm,
        );
        let mut stop = result.err();
        if self.system.cut() != field.target {
            self.partial = Some((field, writer.prefix()));
            self.sync_system_ram();
            let mut stop = stop.unwrap_or_else(|| stopped(self.system.cut(), field.target));
            self.locate(&mut stop);
            return Err(stop);
        }
        let Some(captured) = self.system.intv_finish_field(field, writer) else {
            self.sync_system_ram();
            return Err(stopped(self.system.cut(), field.target));
        };
        let position = self.system.intv_audio_position();
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == position;
        self.digests = captured
            .digest()
            .filter(|_| captured.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        self.capture.projected.clear();
        let info = crate::project_in_domain(&captured, &mut self.capture.projected, from.domain);
        self.capture.view = Some((info, captured.spans.len(), captured.codes.len()));
        self.sync_system_ram();
        self.debugger.expire_step(field.target, &mut stop);
        if let Some(stop) = &mut stop {
            stop.field_finalized = true;
            self.locate(stop);
        }
        Ok(stop)
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.sync_system_ram();
        self.capture.view = None;
        self.shown = false;
        self.partial = None;
        self.debugger.timeline_changed();
        self.digests = None;
        self.surface.clear();
    }

    /// Encode the machine for a file.
    ///
    /// # Errors
    /// Refuses contexts other than a file or this build.
    pub fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        check_context(context)?;
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .intv_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .intv_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
            .map_err(file_error)?;
        bytes.truncate(MAGIC.len() + len);
        Ok(bytes)
    }

    /// Replace the machine with a saved one of the same launch. The machine
    /// is left alone if the state is refused.
    ///
    /// # Errors
    /// Refuses foreign or damaged states and unsupported contexts.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        if self.gate.check().is_err() {
            return Err(StateError::Refused);
        }
        check_context(context)?;
        let bytes = bytes.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        if file::image_epoch(bytes).map_err(file_error)? != self.system.behaviour_epoch() {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .intv_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        let report = self
            .system
            .intv_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        self.gate.record_load_report(report);
        self.after_restore();
        self.restored_jlp_flash(match context {
            StateContext::SameInstance => Lineage::Retained,
            _ => Lineage::Foreign,
        });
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

const fn check_context(context: StateContext) -> Result<(), StateError> {
    match context {
        StateContext::File | StateContext::SameBinary | StateContext::SameInstance => Ok(()),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

impl CoreSession for IntvSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &CAPS
    }

    fn av_info(&self) -> AvInfo {
        let video = self.video();
        let (width, height) = (self.surface.width(), self.surface.height());
        AvInfo {
            width,
            height,
            max_width: width,
            max_height: height,
            aspect: self.surface.aspect(),
            fps: Ratio {
                numerator: self.ticks_per_second().get(),
                denominator: NonZeroU64::new(video.ticks_per_frame()).unwrap_or(NonZeroU64::MIN),
            },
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
        None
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
        if let HostEventKind::Keys { path, down } = event.kind {
            return self.keys_event(event.at, path, &down);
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
            HostEventKind::AtariKeypad { port, rows } => self.keypad_event(port, rows),
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let stop = match self.run_field() {
            Ok(stop) => stop,
            Err(stop) => return RunOutcome::Stopped(stop),
        };
        let shown = ctl.phase != ExecutionPhase::Speculative;
        if shown {
            self.confirm_jlp_flash();
        }
        if ctl.video
            && shown
            && let Some(field) = self.capture.field()
        {
            let pixel_ticks = self.pixel_ticks();
            self.surface.resolve_grid(&field, STIC_NTSC, pixel_ticks);
            self.shown = true;
        }
        if ctl.audio && shown && self.capture.pcm.complete {
            out.audio.push(PcmBatch {
                first: self.capture.pcm.first,
                rate: PCM_RATE,
                frames: &self.capture.pcm.frames,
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

    /// The reset button, and the power switch with the cartridge left in.
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        match kind {
            ResetKind::Soft => {
                self.system.intv_reset().map_err(|_| EventError::Refused)?;
                self.sync_system_ram();
                Ok(())
            }
            ResetKind::PowerOn => {
                self.gate.check()?;
                self.system = Intellivision::power_cycle(&self.system, self.instance)
                    .map_err(|_| EventError::Refused)?;
                self.gate = crate::IntegrityGate::default();
                self.taint_for_cheats();
                *self.recovery = self.system.slot();
                self.after_restore();
                Ok(())
            }
        }
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport::default();
        if self.open_firmware {
            report
                .options
                .push((INTV_FIRMWARE_KEY.into(), INTV_FIRMWARE_OPEN.into()));
        }
        if self.open_firmware || self.gate.outside_writes != 0 {
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        report
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.gate.check().ok()?;
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for IntvSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        let profile = self.system.machine().board().profile();
        match key {
            INTV_MODEL_KEY => MODELS
                .into_iter()
                .find_map(|(model, value, _)| (model == profile.model).then_some(value)),
            INTV_VOICE_KEY => Some(if profile.voice { "on" } else { "off" }),
            INTV_FIRMWARE_KEY => Some(if self.open_firmware {
                INTV_FIRMWARE_OPEN
            } else {
                "auto"
            }),
            _ => None,
        }
    }
}

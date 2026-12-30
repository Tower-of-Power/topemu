// SPDX-License-Identifier: MPL-2.0
//! Philips CD-i host session: one field at a time, two pointing devices and
//! state files at a cut (ADR-0054, ADR-0063, ADR-0065).
//!
//! 1. **Fields.** An interlaced field is handed out alone, a row for a line,
//!    with its parity. The host weaves or doubles the rows. A program that
//!    changes the picture format, and a restored cut inside a field, give one
//!    or two fields that count as incomplete.
//! 2. **Reset.** The player has a power switch and no reset button that a
//!    user can press, so both kinds of reset switch it off and on.
//! 3. **Discs.** The set is fixed when the player is switched on. The user can
//!    open the tray at a cut, put another disc of the set in it and close it
//!    again; the index after the last disc leaves it empty. A disc that the
//!    host cannot read stops the run with a media fault.
//! 4. **Battery RAM.** One save medium with the whole image of the chip, 8 KiB.
//!    The clock is inside it. Its running makes no write: the image is taken
//!    again when the program wrote the memory, a setting of the clock or the
//!    date, so its time is that of the last such write. No stamp goes with
//!    it, so who starts a player from the file gives the date anew.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Play, Slot, System, av,
    cdi::{Cdi, CdiExt, Machine, Output},
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent,
    HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap,
    OptionCategory, OptionDef, OptionSet, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind,
    RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource,
    StateToken, StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory};
use top_time::{CdiStandard, CdiTimebase};

use crate::{
    FrameDigests, Pcm,
    save_set::SaveSet,
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, cd_outcome, stopped},
};

mod input;
mod media;
mod present;
mod saves;
#[cfg(test)]
mod tests;

pub use input::{CDI_POINTER, CDI_SCREEN, CDI_TABLET, POINTER, SCREEN, TABLET};
pub use saves::NVRAM;

use present::{MAX_HEIGHT, MAX_WIDTH, Picture};

const MAGIC: &[u8; 8] = b"TOPCDI\0\x01";
/// More than the 962 frames of the longest field, of 313 lines of 64 us.
const PCM_FRAMES: usize = 1_024;
/// ADR-0054 section 2.
const HZ: NonZeroU64 = NonZeroU64::new(CdiTimebase::TICKS_PER_SECOND).unwrap();

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

const PCM_RATE: Ratio = ratio(SAMPLE_RATE as u64, 1);

const CAPS: SessionCaps = SessionCaps {
    probe: false,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// A running player.
pub struct CdiSession {
    system: System<Cdi>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    picture: Picture,
    pcm: Pcm,
    digests: Option<FrameDigests>,
    devices: Vec<PortDevice>,
    saves: SaveSet,
    told: saves::Told,
    info: CoreInfo,
}

impl CdiSession {
    /// Switch a player on. The battery RAM goes into `saves`, which is empty.
    ///
    /// # Errors
    /// Returns the kernel's error for a state layout it cannot represent.
    pub fn boot(
        machine: Machine,
        instance: NonZeroU64,
        mut saves: SaveSet,
    ) -> Result<Self, StateError> {
        let system = Cdi::power_on(machine, instance).map_err(positional_error)?;
        let battery = system.machine().board().battery();
        saves.add(NVRAM, &battery.image());
        Ok(Self {
            recovery: Box::new(system.slot()),
            picture: Picture::new(rows(&system)),
            told: saves::Told::of(&system),
            saves,
            system,
            instance,
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(PCM_FRAMES),
                complete: true,
            },
            digests: None,
            devices: input::devices(),
            info: CoreInfo {
                name: "TopEmu CD-i".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Philips CD-i".into()],
                content_types: vec!["cue".into(), "chd".into()],
            },
        })
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        HZ
    }

    #[must_use]
    pub const fn system(&self) -> &System<Cdi> {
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
        self.picture.frame()
    }

    /// Run to the next start of a field.
    fn run_field(&mut self, show: bool) -> Result<(), StopReason> {
        let from = self.cut();
        self.digests = None;
        self.picture.clear();
        let Some(field) = self.system.machine().board().field_target(from) else {
            return Err(stopped(from, from));
        };
        let pcm = &mut self.pcm;
        pcm.first = self.system.cdi_audio_position();
        pcm.frames.clear();
        pcm.complete = true;
        let (mut writer, painter) = self.picture.begin();
        let outcome = self.system.run_cdi_with_output(
            &mut Play,
            field.target,
            &mut self.recovery,
            &mut Output {
                frame: &mut av::AvSink {
                    video: &mut writer,
                    audio: pcm,
                },
                fault: |_, _| {},
            },
        );
        let cut = self.system.cut();
        cd_outcome(outcome, cut, field.target, av::SourceId::CdiMcd212 as u8)?;
        let board = self.system.machine().board();
        let Some(captured) = board.finish_field(cut, field, writer) else {
            return Err(stopped(cut, field.target));
        };
        let position = self.system.cdi_audio_position();
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == position;
        self.digests = captured
            .digest()
            .filter(|_| captured.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if show {
            painter.show(&captured, rows(&self.system));
        }
        Ok(())
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.picture.clear();
        self.digests = None;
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
            .cdi_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .cdi_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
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
        check_context(context)?;
        let bytes = bytes.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        if file::image_epoch(bytes).map_err(file_error)? != self.system.behaviour_epoch() {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .cdi_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        self.system
            .cdi_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        self.after_restore();
        self.saves_restored(context);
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

/// Shown rows of a field in the format that the program chose.
fn rows(system: &System<Cdi>) -> u32 {
    system.machine().board().video().raster().active_lines()
}

/// Fields a second of a picture without interlace: 312 or 262 lines.
const fn field_rate(standard: CdiStandard) -> Ratio {
    let lines = match standard {
        CdiStandard::Hz50 => 312,
        CdiStandard::Hz60 => 262,
    };
    ratio(HZ.get(), lines * CdiTimebase::new(standard).line())
}

const fn check_context(context: StateContext) -> Result<(), StateError> {
    match context {
        StateContext::File | StateContext::SameBinary | StateContext::SameInstance => Ok(()),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

impl CoreSession for CdiSession {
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
        AvInfo {
            width: self.picture.width(),
            height: self.picture.height(),
            max_width: MAX_WIDTH,
            max_height: MAX_HEIGHT,
            aspect: self.picture.aspect(),
            fps: field_rate(self.system.machine().board().config().standard),
            sample_rate: PCM_RATE,
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }

    /// A player that was switched on without a disc has none to put in.
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        (self.system.machine().board().disc_count() != 0).then_some(self)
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
            HostEventKind::Gun {
                port,
                secondary: false,
                input,
            } => self.pointer_event(port, input),
            HostEventKind::Attach { path, device } => self.attach(path, device),
            HostEventKind::Reset(kind) => self.reset(kind),
            HostEventKind::DiscEjected(open) => self.move_tray(open),
            HostEventKind::DiscIndex(index) => self.change_disc(index),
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
        if let Err(stop) = self.run_field(ctl.video && shown) {
            return RunOutcome::Stopped(stop);
        }
        if ctl.phase == ExecutionPhase::Retained {
            self.confirm_saves();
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
        RunOutcome::FrameDone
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

    /// Switches the player off and on (note 2 of the module header).
    fn reset(&mut self, _: ResetKind) -> Result<(), EventError> {
        let machine = self.system.machine().power_cycled();
        let machine = machine.map_err(|_| EventError::Refused)?;
        self.system = Cdi::power_on(machine, self.instance).map_err(|_| EventError::Refused)?;
        *self.recovery = self.system.slot();
        self.after_restore();
        Ok(())
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for CdiSession {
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

impl MemoryMap for CdiSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

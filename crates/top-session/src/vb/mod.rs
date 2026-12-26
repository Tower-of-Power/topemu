// SPDX-License-Identifier: MPL-2.0
//! Virtual Boy host session: one display frame at a time, the controller,
//! the battery RAM and state files at a cut (ADR-0046, ADR-0063).
//!
//! A frame is both eyes. The session composes them for the host, and keeps
//! them, so that a changed option applies to a still picture too. A stop of the
//! debugger ([`debug`]) leaves the frame open, and the next run continues it.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Slot, System,
    av::{self, Retain},
    vb::{FrameTarget, LaunchError, VirtualBoy, VirtualBoyExt, machine::Machine},
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EnhancementClass, EventError, ExecutionPhase, FrameOutputs,
    FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl,
    MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch, PortDevice,
    PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext,
    StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory};

use crate::{
    FrameDigests, Pcm,
    save_set::{Lineage, SaveSet},
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, stopped},
};

mod cheats;
mod colour;
mod colour_pack;
mod debug;
mod depth;
mod hardware_view;
mod input;
mod present;
mod repaint;
mod saves;
#[cfg(test)]
mod tests;
mod video_view;

pub use colour_pack::{ColourPack, MAX_PACK_BYTES, PackFault, crc32};
pub use input::{PAD, VB_PAD};
pub use present::{
    LIGHT_PROFILE, OPTION_KEYS, VB_3D_KEY, VB_AUTO_COLOUR_KEY, VB_PACKS_KEY, VB_SWAP_EYES_KEY,
    VB_TINT_KEY, vb_option_schema,
};
use present::{Picture, measure};
pub use saves::PAK_SAVE;

const MAGIC: &[u8; 8] = b"TOPVBOY\x01";
/// Dots of one eye.
const WIDTH: u32 = 384;
const HEIGHT: u32 = 224;
/// 48 kHz frames in a display frame of 20 ms.
const PCM_FRAMES: usize = 960;
/// ADR-0046 section 2.
const HZ: NonZeroU64 = NonZeroU64::new(26_460_000_000).unwrap();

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

/// A running console.
pub struct VbSession {
    system: System<VirtualBoy>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    picture: Picture,
    pcm: Pcm,
    /// The frame that a debugger stop interrupted, and its pictures so far.
    partial: Option<(FrameTarget, [av::FieldPrefix; 2])>,
    debugger: debug::Debugger,
    cheats: top_cheats::Patches,
    digests: Option<FrameDigests>,
    saves: SaveSet,
    devices: Vec<PortDevice>,
    options: Vec<OptionDef>,
    info: CoreInfo,
}

impl VbSession {
    /// Power the console on with this ROM image, and with the battery RAM of
    /// a save file if there is one.
    ///
    /// # Errors
    /// Refuses an image no game pak can hold and a save file of another size.
    pub fn boot(
        rom: Box<[u8]>,
        saved: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, LaunchError> {
        let system = match saved {
            Some(saved) => VirtualBoy::power_on_saved(rom, None, saved, instance),
            None => VirtualBoy::power_on(rom, None, instance),
        }?;
        let ram = system.machine().parts().pak.ram();
        Ok(Self {
            saves: saves::set(ram.map(top_state::MemBlock::bytes)),
            recovery: Box::new(system.slot()),
            system,
            instance,
            picture: Picture::new(),
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(PCM_FRAMES),
                complete: true,
            },
            partial: None,
            debugger: debug::Debugger::default(),
            cheats: top_cheats::Patches::new(),
            digests: None,
            devices: input::devices(),
            options: vb_option_schema(),
            info: CoreInfo {
                name: "TopEmu Virtual Boy".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Virtual Boy".into()],
                content_types: vec!["vb".into()],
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
    pub const fn system(&self) -> &System<VirtualBoy> {
        &self.system
    }

    /// Colour the picture with the player's pack (`.vbcp`), or with none. It
    /// starts with the next frame that the game draws, and only the picture
    /// changes.
    ///
    /// # Errors
    /// Refuses a file that is no pack, is damaged or names another game. The
    /// pack in use stays then.
    pub fn use_colour_pack(&mut self, file: Option<&[u8]>) -> Result<(), PackFault> {
        let pack = file.map(ColourPack::read).transpose()?;
        let rom = self.system.machine().parts().pak.rom();
        if pack.as_ref().and_then(|pack| pack.is_for(rom)) == Some(false) {
            return Err(PackFault::OtherGame);
        }
        self.picture.use_pack(pack);
        Ok(())
    }

    /// Digests of the last frame, if it was complete.
    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// The last picture of the present timeline.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    /// Run to the next display frame, or to an earlier stop of the debugger. A
    /// stop at the end of the frame is returned with a finished frame. A
    /// frame entered at a restored cut that is not a boundary comes out
    /// incomplete.
    fn run_display_frame(&mut self) -> Result<Option<StopReason>, StopReason> {
        let from = self.cut();
        let open = self.partial.take();
        if open.is_none() {
            self.apply_cheats();
        }
        self.digests = None;
        let next = open.map(|(frame, _)| frame);
        let Some(frame) = next.or_else(|| self.system.vb_frame_target()) else {
            self.picture.clear();
            return Err(stopped(from, from));
        };
        let pcm = &mut self.pcm;
        let origins = self.picture.wants_origins();
        let (mut writer, colours) = self.picture.begin();
        if let Some((_, pictures)) = open {
            writer.resume(pictures);
        } else {
            pcm.first = self.system.vb_audio_position();
            pcm.frames.clear();
            pcm.complete = true;
        }
        let result = debug::play(
            &mut self.system,
            &mut self.debugger,
            &frame,
            &mut self.recovery,
            &mut writer,
            (colours, origins),
            pcm,
        );
        if self.system.cut() != frame.target {
            self.partial = Some((frame, writer.mark()));
            let cut = self.system.cut();
            let mut stop = result.err().unwrap_or_else(|| stopped(cut, frame.target));
            self.locate(&mut stop);
            return Err(stop);
        }
        let Some(views) = self.system.vb_finish_frame(frame, writer) else {
            return Err(stopped(self.system.cut(), frame.target));
        };
        let position = self.system.vb_audio_position();
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == position;
        let taken = measure(&views);
        self.digests = taken
            .digest
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        self.picture.keep(&taken);
        let mut stop = result.err();
        self.debugger.frame_ended(frame.target, &mut stop);
        if let Some(stop) = &mut stop {
            stop.field_finalized = true;
            self.locate(stop);
        }
        Ok(stop)
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.picture.clear();
        self.partial = None;
        self.debugger.timeline_changed();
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
            .vb_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .vb_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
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
            .vb_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        self.system
            .vb_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        self.after_restore();
        self.restored_battery(match context {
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

impl CoreSession for VbSession {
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
            height: HEIGHT,
            max_width: 2 * WIDTH,
            max_height: HEIGHT,
            aspect: self.picture.aspect(),
            fps: ratio(50, 1),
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
        let cut = self.cut();
        match event.at {
            Some(at) if at.domain != cut.domain => return Err(EventError::Unsupported),
            Some(at) if at.edge < cut.edge => return Err(EventError::Past),
            Some(at) if at.edge > cut.edge => return Err(EventError::Unsupported),
            _ => {}
        }
        match event.kind {
            HostEventKind::Reset(kind) => self.reset(kind),
            HostEventKind::Option { key, value } if self.picture.set(&key, &value) => Ok(()),
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let stop = match self.run_display_frame() {
            Ok(stop) => stop,
            Err(stop) => return RunOutcome::Stopped(stop),
        };
        let shown = ctl.phase != ExecutionPhase::Speculative;
        if shown {
            self.confirm_battery();
        }
        if ctl.video && shown {
            self.picture.show();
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

    /// The console has a power switch and no reset button. Both kinds switch
    /// it off and on with the pak left in, whose battery keeps the RAM.
    fn reset(&mut self, _: ResetKind) -> Result<(), EventError> {
        self.system = VirtualBoy::power_cycle(&self.system, self.instance)
            .map_err(|_| EventError::Refused)?;
        *self.recovery = self.system.slot();
        self.after_restore();
        self.picture.power_on();
        Ok(())
    }

    fn integrity(&self) -> IntegrityReport {
        let options = OPTION_KEYS
            .iter()
            .filter_map(|&key| Some((key.into(), self.value(key)?.into())))
            .collect();
        let mut enhancements = Vec::new();
        if !self.cheats.is_empty() {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        if self.picture.wants_origins() {
            enhancements.push(EnhancementClass::InformedPresentation);
        }
        IntegrityReport {
            options,
            hacks: Vec::new(),
            enhancements,
        }
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for VbSession {
    /// Every option is about how the picture is shown.
    fn redraws_held_picture(&self, key: &str) -> bool {
        OPTION_KEYS.contains(&key)
    }

    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.picture.value(key)
    }
}

impl MemoryMap for VbSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

// SPDX-License-Identifier: MPL-2.0
//! `PlayStation` host session: one field at a time, two digital pads, the reset
//! button, the lid with the discs under it, and state files at a cut
//! (ADR-0053).
//!
//! A program can change the display mode inside a field, and the end of the
//! field moves with it. A frame is therefore a run that ends where the machine
//! says that a field has ended, and the time it takes is not fixed.
//!
//! Memory cards go in at boot and by `Insert`, and come out by `Attach` with
//! device 0 (ADR-0070 §2.4). A slot has to be empty before another card goes in.
//! The real card has no write-protect switch and no clock, so an event with
//! either is refused. What a program writes to a card is offered to the host at
//! the end of a field that is not a prediction.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Slot, System, av,
    psx::{CARD_LEN, ConsoleProfile, DiscSet, Machine, OTHER_CARD, PowerOnError, Psx, PsxExt},
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DevicePath, EventError, ExecutionPhase,
    FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch, PortDevice, PortSet,
    Probe, Ratio, ResetKind, RunControl, RunOutcome, SaveId, SessionCaps, StateContext, StateError,
    StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory};

use crate::{
    FrameDigests, Pcm,
    save_set::{ImageDigest, Lineage, SaveSet, UnitTag},
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, stopped},
};

mod cheats;
mod debug;
mod input;
mod present;
mod symbols;
#[cfg(test)]
mod tests;

pub use input::{CONSOLE_CONTROLS, DIGITAL_PAD, PAD_CONTROLS};
use present::{ASPECT, MAX_HEIGHT, MAX_WIDTH, Picture, Screen};

const MAGIC: &[u8; 8] = b"TOPPSX\0\x01";
/// More 48 kHz frames than the longest field has, with room for the end of a
/// transfer that crosses the cut.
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

/// The memory card in each slot at boot: which one it is, and its contents.
pub type Cards<'a> = [Option<(UnitTag, &'a [u8; CARD_LEN])>; 2];

/// The device id of a memory card in its slot.
pub const MEMORY_CARD: u32 = 1;

/// The save medium of the card in slot 0 or 1. The slots are the connectors
/// after those of the controllers (ADR-0065 §1), and the card is the only
/// declaration of the family.
#[must_use]
pub const fn card_id(slot: usize) -> SaveId {
    SaveId {
        console: 0,
        decl: 0,
        at: DevicePath::port(if slot == 0 { 2 } else { 3 }),
    }
}

/// The slot at this path.
fn card_slot(path: DevicePath) -> Option<usize> {
    [0, 1].into_iter().find(|&slot| card_id(slot).at == path)
}

/// A running console.
pub struct PsxSession {
    system: System<Psx>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    /// Lines and video clocks of a field without interlace, in ticks.
    refresh: Ratio,
    picture: Picture,
    screen: Screen,
    pcm: Pcm,
    /// The field that a debugger stop interrupted, with the completed field
    /// count before it started and the captured lines so far.
    partial: Option<(u64, av::FieldPrefix)>,
    debugger: debug::Debugger,
    cheats: top_cheats::Patches,
    gate: crate::IntegrityGate,
    digests: Option<FrameDigests>,
    /// Discs in the set of this launch.
    discs: u32,
    devices: Vec<PortDevice>,
    /// The cards, those that left included.
    saves: SaveSet,
    info: CoreInfo,
}

impl PsxSession {
    /// Powers a console on with a digital pad in each connector, these cards
    /// in the slots and the first disc of the set in the drive. The caller has
    /// identified the firmware; the console starts without a disc if the set
    /// is empty.
    ///
    /// # Errors
    /// Refuses a firmware image of another size.
    pub fn boot(
        profile: ConsoleProfile,
        firmware: Box<[u8]>,
        discs: DiscSet,
        cards: Cards<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        let count = u32::try_from(discs.discs().len()).unwrap_or(u32::MAX);
        let mut system = Psx::power_on(profile, firmware, discs, instance)?;
        let mut saves = SaveSet::new();
        for (place, card) in cards.into_iter().enumerate() {
            system
                .psx_set_pad(place, true)
                .map_err(PowerOnError::State)?;
            // A card is in one slot at a time. A host that gives the same one
            // for both has it in the first; the second stays empty.
            if let Some((unit, contents)) = card
                && saves.put_in(card_id(place), unit, contents)
            {
                system
                    .psx_insert_card(place, unit, contents)
                    .map_err(PowerOnError::State)?;
            }
        }
        let time = system.machine().board().timebase();
        let lines = u64::from(profile.video.lines_progressive());
        Ok(Self {
            recovery: Box::new(system.slot()),
            system,
            instance,
            refresh: ratio(time.ticks_per_second(), lines * time.line()),
            picture: Picture::new(),
            screen: Screen::new(),
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(PCM_FRAMES),
                complete: true,
            },
            partial: None,
            debugger: debug::Debugger::default(),
            cheats: top_cheats::Patches::new(),
            gate: crate::IntegrityGate::default(),
            digests: None,
            discs: count,
            devices: input::devices(),
            saves,
            info: CoreInfo {
                name: "TopEmu PlayStation".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["PlayStation".into()],
                content_types: vec!["cue".into(), "chd".into()],
            },
        })
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// Ticks of the time grid in a second. Consoles of other regions have
    /// another grid.
    #[must_use]
    pub const fn ticks_per_second(&self) -> u64 {
        let time = self.system.machine().board().timebase();
        time.ticks_per_second()
    }

    #[must_use]
    pub const fn system(&self) -> &System<Psx> {
        &self.system
    }

    /// The contents of the card in slot 0 or 1 at the cut.
    #[must_use]
    pub fn card(&self, slot: usize) -> Option<&[u8]> {
        self.system.psx_card(slot)
    }

    /// What of the cards still has to reach the disk.
    #[must_use]
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    fn confirm_cards(&mut self) {
        for slot in 0..2 {
            if let Some(card) = self.system.psx_card(slot) {
                self.saves.confirm(card_id(slot), card);
            }
        }
    }

    /// The machine went to another state, with the same cards in the slots.
    fn restored_cards(&mut self, lineage: Lineage) {
        for slot in 0..2 {
            if let Some(card) = self.system.psx_card(slot) {
                self.saves.restored(card_id(slot), card, lineage);
            }
        }
    }

    /// Puts the card with this image from the shelf into an empty slot.
    fn insert_card(
        &mut self,
        path: DevicePath,
        unit: UnitTag,
        image: &ImageDigest,
    ) -> Result<(), EventError> {
        let slot = card_slot(path).ok_or(EventError::Unsupported)?;
        let id = card_id(slot);
        let image = self.saves.shelved(image).ok_or(EventError::Refused)?;
        let contents = image[..].try_into().map_err(|_| EventError::Refused)?;
        if self.saves.unit(id).is_some() || !self.saves.put_in(id, unit, &image) {
            return Err(EventError::Refused);
        }
        self.system
            .psx_insert_card(slot, unit, contents)
            .map_err(|_| {
                self.saves.take_out(id);
                EventError::Refused
            })
    }

    /// Takes the card out of a slot. An empty one stays empty.
    fn take_card(&mut self, path: DevicePath) -> Result<(), EventError> {
        let slot = card_slot(path).ok_or(EventError::Unsupported)?;
        let id = card_id(slot);
        let Some(card) = self.system.psx_card(slot) else {
            return Ok(());
        };
        // The contents at this cut are the last ones (ADR-0070 U10).
        let last = card.to_vec();
        self.system
            .psx_set_card(slot, None)
            .map_err(|_| EventError::Refused)?;
        self.saves.confirm(id, &last);
        self.saves.take_out(id);
        Ok(())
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

    /// Runs to the end of the present field, or to an earlier debugger stop,
    /// and draws a completed field if it is to be shown.
    fn run_field(&mut self, show: bool) -> Result<Option<StopReason>, StopReason> {
        let open = self.partial.take();
        if open.is_none() {
            if self.apply_cheats().is_err() {
                return Err(stopped(self.cut(), self.cut()));
            }
            self.digests = None;
            self.pcm.first = self.system.psx_audio_position();
            self.pcm.frames.clear();
            self.pcm.complete = true;
        }
        let before = open.map_or_else(|| self.system.psx_fields_completed(), |(before, _)| before);
        let mut writer = self.picture.begin();
        if let Some((_, prefix)) = open {
            writer.resume(prefix);
        }
        let mut stop = None;
        while self.system.psx_fields_completed() == before {
            let cut = self.system.cut();
            let Some(target) = self.system.psx_field_candidate() else {
                self.partial = Some((before, writer.prefix()));
                return Err(stopped(cut, cut));
            };
            if let Err(mut reason) = debug::play(
                &mut self.system,
                &mut self.debugger,
                show,
                target,
                &mut self.recovery,
                &mut writer,
                &mut self.pcm,
            ) {
                if self.system.psx_fields_completed() == before {
                    self.partial = Some((before, writer.prefix()));
                    self.locate(&mut reason);
                    return Err(reason);
                }
                stop = Some(reason);
                break;
            }
        }
        let Some(field) = self.system.psx_finish_field(writer) else {
            let cut = self.system.cut();
            return Err(stopped(cut, cut));
        };
        self.pcm.complete &=
            self.pcm.first + self.pcm.frames.len() as u64 == self.system.psx_audio_position();
        self.digests = field
            .info
            .complete
            .then(|| field.digest())
            .flatten()
            .zip(self.pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if show {
            let time = self.system.machine().board().timebase();
            self.screen.show(&field, time.video_clock());
            self.debugger.field_ended(self.system.cut(), &mut stop);
            if let Some(stop) = &mut stop {
                stop.field_finalized = true;
                self.locate(stop);
            }
        }
        Ok(stop)
    }

    /// The button restarts the field on the same timeline. The replacement
    /// controller can immediately report an open lid, even if the previous
    /// controller also had an unacknowledged response.
    fn after_soft_reset(&mut self) {
        self.partial = None;
        self.debugger.end_step();
        self.debugger.lid_response(self.system.machine());
    }

    /// Forgets what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.screen.clear();
        self.partial = None;
        self.debugger.timeline_changed();
        self.digests = None;
    }

    /// Encodes the machine for a file.
    ///
    /// # Errors
    /// Refuses contexts other than a file or this build.
    pub fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        check_context(context)?;
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .psx_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .psx_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
            .map_err(file_error)?;
        bytes.truncate(MAGIC.len() + len);
        Ok(bytes)
    }

    /// Replaces the machine with a saved one of the same launch. The machine
    /// is left alone if the state is refused.
    ///
    /// # Errors
    /// Refuses foreign or damaged states, unsupported contexts, and with
    /// [`StateError::OtherUnit`] a state that had another card in a slot.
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
            .psx_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        let report = match self
            .system
            .psx_load_file(bytes, &mut scratch, &mut directory)
        {
            Ok(report) => report,
            Err(error) => {
                if error
                    == file::Error::Scalar(top_state::StateError::IncompatibleOption(OTHER_CARD))
                {
                    let cards = scratch.scalars().cards();
                    self.saves
                        .same_units([0, 1].map(|slot| (card_id(slot), cards[slot])))?;
                }
                return Err(file_error(error));
            }
        };
        self.gate.record_load_report(report);
        self.after_restore();
        self.restored_cards(match context {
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

const fn event_error(error: ControlError) -> EventError {
    match error {
        ControlError::Unsupported | ControlError::Invalid => EventError::Unsupported,
        ControlError::Refused => EventError::Refused,
    }
}

impl CoreSession for PsxSession {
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
        let (width, height) = self.screen.size();
        AvInfo {
            width,
            height,
            max_width: MAX_WIDTH,
            max_height: MAX_HEIGHT,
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
                device: MEMORY_CARD,
                medium,
                image,
                protected: false,
                away: 0,
            } => self.insert_card(path, medium, &image),
            HostEventKind::Attach { path, device: 0 } => self.take_card(path),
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
        let stop = match self.run_field(shown) {
            Ok(stop) => stop,
            Err(stop) => return RunOutcome::Stopped(stop),
        };
        if shown {
            self.confirm_cards();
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

    /// `Soft` presses the reset button for a moment. `PowerOn` switches the
    /// console off and on, with everything left where it is.
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        match kind {
            ResetKind::Soft => {
                self.system
                    .psx_reset(&mut ())
                    .map_err(|_| EventError::Refused)?;
                self.after_soft_reset();
                Ok(())
            }
            ResetKind::PowerOn => {
                self.gate.check()?;
                self.system = Psx::power_cycle(&self.system, self.instance)
                    .map_err(|_| EventError::Refused)?;
                self.gate = crate::IntegrityGate::default();
                self.taint_for_cheats();
                *self.recovery = self.system.slot();
                self.after_restore();
                // Power-on samples the lid anew at tick zero. Loading a saved
                // controller with an already pending response does not.
                self.debugger.lid_response(self.system.machine());
                Ok(())
            }
        }
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport::default();
        if self.gate.outside_writes != 0 {
            report
                .enhancements
                .push(top_host_api::EnhancementClass::MachineAltering);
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

/// The session has no options yet.
impl OptionSet for PsxSession {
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

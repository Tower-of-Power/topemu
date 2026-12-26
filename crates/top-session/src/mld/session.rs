// SPDX-License-Identifier: MPL-2.0
//! Mega LD owns a fixed PAC/media binding and drives it at field cuts.
use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::{
    cmp::Ordering,
    mem,
    num::{NonZeroU8, NonZeroU64},
};
use sha2::{Digest, Sha256};
use top_core::{
    CdLoadError, CdMachine, InputEvent, LdSide, MdCd, MdOutput, Mode2Config, Slot, System,
};
use top_host_api::{
    AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, Effect, EffectSink, EventError,
    ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryMap, OptionSet, PortDevice, PortSet, Probe, ResetKind, RunControl,
    RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken, Time,
    VideoOut,
};

use super::{Completion, Evidence, Fault, Output, Projection, Request, Worker};
use crate::{
    Capture, CdSwap, CdSwapMovie, CdSwapReplayError, EffectJournal, IntegrityClaim, MdSettings,
    NativeSession, RewindCapture, RewindResult, SaveStoreId, SaveWrite, WriteAck,
    history::History,
    md::{event_error, md_buttons, md_port},
    rewind::RewindPicture,
    state::positional_error,
};

mod integrity;
pub use integrity::{Checkpoint, CheckpointMismatch, ClaimError, ReplayError, ReplayIdentity};

/// A Mega LD session. The machine owns the ordered side manifest, and the
/// presentation adapter owns the immutable picture sources for that manifest.
pub struct MldSession {
    cd: NativeSession<MdCd>,
    prediction: Option<Box<Prediction>>,
    rewind: Option<History<CdMachine, RewindField>>,
    retained_field: Option<(Time, FieldOutput)>,
    journal: EffectJournal,
    depth: Option<NonZeroU8>,
    claim: Option<integrity::Claim>,
    claim_failure: Option<Box<CheckpointMismatch>>,
    claim_refusal: Option<(IntegrityClaim, ClaimError)>,
    hash_cache: Option<top_state::HashCache>,
    initial_backup: [u8; 32],
    swap_recording: u64,
}

struct Prediction {
    /// The confirmed cut, when the mirror of the history cannot hold it.
    slot: Option<Slot<CdMachine>>,
    capture: Capture,
    output: MdOutput,
}

#[derive(Clone, Default)]
struct FieldOutput {
    evidence: Option<Evidence>,
    picture: Option<Request>,
}

struct RewindField {
    output: FieldOutput,
    swap_mark: Option<(u64, usize)>,
}

impl RewindPicture for RewindField {
    fn retained_bytes(&self) -> usize {
        core::mem::size_of::<Self>()
            + self
                .output
                .picture
                .as_ref()
                .map_or(0, Request::retained_bytes)
    }
}

/// A typed Slot for this PAC configuration.
pub struct MldSlot {
    machine: Slot<CdMachine>,
    index: u64,
}

impl MldSession {
    /// Power on a PAC bound to this ordered side set. The optional worker
    /// resolves the same side identities. Without it, take the sealed request.
    /// The caller assigns a distinct instance ID to each live machine lineage.
    ///
    /// # Errors
    /// Refuses incompatible firmware, machine options or a malformed set.
    pub fn new(
        config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        sides: Vec<LdSide>,
        inserted: Option<u32>,
        worker: Option<Box<dyn Worker>>,
    ) -> Result<Self, CdLoadError> {
        let system =
            System::power_on_sega_pac_with_sides(config, tmss_rom, instance, sides, inserted)?;
        Ok(Self::bind(system, worker))
    }

    /// # Errors
    /// Refuses a malformed synthetic PAC configuration.
    #[cfg(feature = "pac-test-fixtures")]
    #[doc(hidden)]
    pub fn from_authored_pac(
        config: Mode2Config,
        instance: NonZeroU64,
        sides: Vec<LdSide>,
        inserted: Option<u32>,
        worker: Option<Box<dyn Worker>>,
    ) -> Result<Self, CdLoadError> {
        Ok(Self::bind(
            System::power_on_authored_pac(config, instance, sides, inserted)?,
            worker,
        ))
    }

    #[cfg(feature = "pac-test-fixtures")]
    #[doc(hidden)]
    #[must_use]
    pub fn authored_pac_position(&self) -> (u8, i32) {
        self.cd.system.authored_pac_position()
    }

    /// Apply the desktop's resolved defaults and per-game options at cold boot.
    ///
    /// # Errors
    /// Refuses incompatible firmware/media or invalid controller configuration.
    pub fn configured(
        mut settings: MdSettings,
        bios: top_core::CdBios,
        instance: NonZeroU64,
        sides: Vec<LdSide>,
        inserted: Option<u32>,
        worker: Option<Box<dyn Worker>>,
    ) -> Result<Self, CdLoadError> {
        let mut system = System::power_on_sega_pac_with_sides(
            settings.disc_boot_config(bios, false),
            Box::default(),
            instance,
            sides,
            inserted,
        )?;
        settings.configure_ports(&mut system)?;
        let depth = settings
            .value(crate::settings::RUN_AHEAD_KEY)
            .and_then(|value| value.parse().ok());
        let mut session = Self::bind_with_settings(system, settings, worker);
        session.depth = depth;
        Ok(session)
    }

    fn bind(system: System<MdCd>, worker: Option<Box<dyn Worker>>) -> Self {
        let settings = MdSettings::new(system.md_board(), system.md_options());
        Self::bind_with_settings(system, settings, worker)
    }

    fn bind_with_settings(
        system: System<MdCd>,
        settings: MdSettings,
        worker: Option<Box<dyn Worker>>,
    ) -> Self {
        let manifest = system.cd_media_digest();
        let initial_backup = Sha256::digest(system.export_cd_bram()).into();
        let mut cd = NativeSession::configured_media(system, settings, manifest);
        let output = cd.staging.ld.as_mut().unwrap();
        output.worker = worker;
        output.defer = true;
        Self {
            cd,
            prediction: None,
            rewind: None,
            retained_field: None,
            journal: EffectJournal::default(),
            depth: None,
            claim: None,
            claim_failure: None,
            claim_refusal: None,
            hash_cache: None,
            initial_backup,
            swap_recording: 0,
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.cd.cut()
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        self.cd.ticks_per_second()
    }

    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.cd.slot_ready()
    }

    /// # Errors
    /// A complete retained field is required for a user slot.
    pub fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.cd.save_slot(label)
    }

    /// # Errors
    /// Refuses an invalid or incompatible user slot, or an active integrity claim.
    pub fn load_user(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.cd.load_slot(bytes)?;
        self.user_load();
        Ok(())
    }

    /// # Errors
    /// Refuses an unavailable undo point or an active integrity claim.
    pub fn undo_user_load(&mut self) -> Result<(), StateError> {
        self.cd.undo_load()?;
        self.user_load();
        Ok(())
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.rewind.as_ref().map_or((0, 0, false), History::usage)
    }

    #[must_use]
    pub fn export_cd_bram(&self) -> &[u8] {
        self.cd.export_cd_bram()
    }

    /// # Errors
    /// Refuses an invalid backup image or an active integrity claim.
    pub fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), top_host_api::DebugError> {
        self.cd.import_cd_bram(bytes)
    }

    #[must_use]
    pub fn persisted_cd_bram(&self) -> &[u8] {
        self.cd.persisted_save_store(SaveStoreId::CdBram)
    }

    fn prefetch(&mut self) {
        let keys = self.cd.system.ld_prefetch_pictures();
        if keys.iter().any(Option::is_some)
            && let Some(worker) = &mut self.output_mut().worker
        {
            worker.prefetch(keys);
        }
    }

    #[must_use]
    pub fn mounted_media(&self) -> crate::MountedMedia {
        self.cd.mounted_media()
    }

    #[must_use]
    pub fn evidence(&self) -> Option<Evidence> {
        self.output().evidence
    }

    #[must_use]
    pub fn resolved_video(&self) -> Option<Result<&Projection, &Fault>> {
        self.output().result.as_ref().map(Result::as_ref)
    }

    /// The host must accept an asynchronous completion before the next
    /// advancing run clears the selected pass.
    pub fn take_mld_request(&mut self) -> Option<Request> {
        self.output_mut().packet.take()
    }

    /// Accept only the selected pass of this session, including a prediction
    /// sealed before its private restore.
    pub fn accept_mld(&mut self, completion: Completion) -> bool {
        self.output_mut().accept(completion)
    }

    #[must_use]
    pub fn decode_stats(&self) -> super::DecodeStats {
        self.output()
            .worker
            .as_ref()
            .map_or_else(Default::default, |worker| worker.stats())
    }

    #[must_use]
    pub fn picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.output().frame()
    }

    fn output(&self) -> &Output {
        self.cd.staging.ld.as_deref().unwrap()
    }

    fn output_mut(&mut self) -> &mut Output {
        self.cd.staging.ld.as_deref_mut().unwrap()
    }

    /// # Errors
    /// Refuses a provisional or incompatible state image.
    pub fn state_hash(&mut self) -> Result<top_core::StateHash, StateError> {
        let system = &mut self.cd.system;
        let cache = self.hash_cache.get_or_insert_with(|| system.hash_tools().1);
        system
            .state_hash(&mut self.cd.staging.states.scratch, cache)
            .map_err(positional_error)
    }

    /// # Errors
    /// Refuses a provisional snapshot.
    pub fn save_slot(&mut self) -> Result<MldSlot, StateError> {
        let mut machine = self.cd.system.slot();
        self.cd
            .system
            .save(&mut machine)
            .map_err(positional_error)?;
        Ok(MldSlot {
            machine,
            index: self.cd.next_index,
        })
    }

    /// # Errors
    /// Refuses a user load during a claim or a Slot for another machine.
    pub fn load_slot(&mut self, slot: &mut MldSlot) -> Result<(), StateError> {
        self.cd.check_load()?;
        self.cd
            .system
            .load(&mut slot.machine)
            .map_err(positional_error)?;
        self.cd.next_index = slot.index;
        self.user_load();
        Ok(())
    }

    fn user_load(&mut self) {
        if let Some(history) = &mut self.rewind {
            history.forget();
        }
        self.cd.staging.swap_movie = None;
        self.restored();
    }

    fn restored(&mut self) {
        self.cd.loaded(true);
        self.cd.integrity_gate.cold_boot_invalidated = true;
        self.cd.staging.restore_cd_bram(&self.cd.system);
        self.retained_field = None;
        self.journal.discard();
    }

    #[must_use]
    pub fn run_ahead_depth(&self) -> Option<NonZeroU8> {
        self.depth.filter(|_| self.claim.is_none())
    }

    /// # Errors
    /// Prediction is unavailable during an integrity claim.
    pub fn set_run_ahead_depth(&mut self, depth: Option<NonZeroU8>) -> Result<(), ControlError> {
        if depth.is_some() && self.claim.is_some() {
            return Err(ControlError::Refused);
        }
        self.depth = depth;
        self.cd.staging.recovery = None;
        if depth.is_none() {
            self.prediction = None;
        }
        Ok(())
    }

    /// Keep a rewind history within the given byte and field limits. The host
    /// adds the cut of each field with [`Self::capture_rewind`].
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if self.claim.is_some() || fields == 0 || bytes <= self.cd.positional_len() {
            return false;
        }
        if let Some(history) = &mut self.rewind {
            history.set_limits(bytes, fields);
        } else {
            self.rewind = Some(History::new(&self.cd.system, bytes, fields));
            self.cd.staging.recovery = None;
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.rewind = None;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.rewind
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    /// # Errors
    /// Refuses a gated load, an unavailable cut or an invalid reconstruction.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.cd.check_load()?;
        let history = self.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let field = history.rewind(&mut self.cd.system, fields)?;
        self.cd.next_index = history.index();
        self.restored();
        let mark = field.as_ref().and_then(|field| field.swap_mark);
        if let Some(movie) = &mut self.cd.staging.swap_movie {
            if let Some((_, count)) = mark.filter(|(id, _)| *id == self.swap_recording) {
                movie.events.truncate(count);
            } else {
                self.cd.staging.swap_movie = None;
            }
        }
        if let Some(field) = field {
            self.output_mut().evidence = field.output.evidence;
            self.remember_field(field.output.picture.clone());
            if let Some(req) = &field.output.picture {
                self.output_mut().publish(req.clone());
            }
        }
        Ok(())
    }

    fn remember_field(&mut self, picture: Option<Request>) {
        self.retained_field = Some((
            self.cut(),
            FieldOutput {
                evidence: self.evidence(),
                picture,
            },
        ));
    }

    /// Keep the present cut, if it is one between two fields. A cut that is
    /// kept already gives its job for the worker again.
    ///
    /// # Errors
    /// Refuses an invalid checkpoint. The history keeps its earlier cuts.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let ended = self
            .retained_field
            .as_ref()
            .is_some_and(|(at, _)| *at == cut);
        if cut.edge != 0 && !ended && !self.cd.at_field_boundary() {
            return Ok(None);
        }
        let Some(history) = &mut self.rewind else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            return Ok(history.latest_capture());
        }
        let swap_mark = self
            .cd
            .staging
            .swap_movie
            .as_ref()
            .map(|movie| (self.swap_recording, movie.events.len()));
        let output = self
            .retained_field
            .as_ref()
            .filter(|(at, _)| *at == cut)
            .map_or_else(FieldOutput::default, |(_, output)| output.clone());
        let field = RewindField { output, swap_mark };
        let index = self.cd.next_index;
        history.capture_numbered(&mut self.cd.system, index, Some(Arc::new(field)))
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.rewind
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    pub fn begin_swap_movie(&mut self) {
        self.swap_recording = self.swap_recording.wrapping_add(1);
        self.cd.begin_swap_movie();
    }

    pub fn finish_swap_movie(&mut self) -> Option<CdSwapMovie> {
        self.cd.finish_swap_movie()
    }

    /// # Errors
    /// Refuses a foreign recording, invalid cut or a live source during a claim.
    pub fn replay_swap_event(
        &mut self,
        movie: &CdSwapMovie,
        index: usize,
    ) -> Result<(), CdSwapReplayError> {
        if self.claim.is_some() {
            return Err(CdSwapReplayError::Event(EventError::Refused));
        }
        self.cd.replay_swap_event(movie, index)?;
        self.cd.integrity_gate.cold_boot_invalidated = true;
        Ok(())
    }

    /// # Errors
    /// Refuses imports after execution, other input, a load, or claim entry.
    pub fn load_initial_cd_bram(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.cd.check_load()?;
        if self.cd.integrity_gate.cold_boot_invalidated {
            return Err(StateError::Refused);
        }
        self.cd.load_initial_cd_bram(bytes)?;
        self.initial_backup = Sha256::digest(bytes).into();
        Ok(())
    }

    pub fn save_store_write(&mut self) -> Option<&SaveWrite> {
        self.cd.save_store_write(SaveStoreId::CdBram)
    }

    pub fn acknowledge_save_store(&mut self, id: u64, ack: WriteAck) -> bool {
        self.cd.acknowledge_save_store(SaveStoreId::CdBram, id, ack)
    }

    fn apply_input(&mut self, event: HostEvent) -> Result<(), EventError> {
        use HostEventKind::{DiscEjected, DiscIndex, Pad, Reset};
        match event.kind {
            DiscEjected(_) | DiscIndex(_) => {
                if let Some(at) = event.at.filter(|at| *at != self.cut()) {
                    return Err(match self.cd.system.compare_cd_cuts(at, self.cut()) {
                        Some(Ordering::Less) => EventError::Past,
                        _ => EventError::Unsupported,
                    });
                }
                let swap = match event.kind {
                    DiscEjected(open) => CdSwap::Tray(open),
                    DiscIndex(side) => CdSwap::Disc(side),
                    _ => unreachable!(),
                };
                self.cd.apply_media_event(swap)
            }
            Pad { port, buttons } => {
                let at = event
                    .at
                    .filter(|at| *at != self.cut())
                    .unwrap_or_else(|| self.cd.system.next_md_tick());
                self.cd
                    .system
                    .submit_input(at, md_port(port)?, InputEvent::Pad(md_buttons(buttons)))
                    .map_err(event_error)
            }
            Reset(ResetKind::Soft) => {
                let at = event
                    .at
                    .filter(|at| *at != self.cut())
                    .unwrap_or_else(|| self.cd.system.next_md_tick());
                self.cd.system.submit_soft_reset(at).map_err(event_error)
            }
            HostEventKind::Option { ref key, ref value }
                if key == crate::settings::RUN_AHEAD_KEY =>
            {
                let depth = value.parse().ok();
                if depth.is_some() && self.claim.is_some() {
                    return Err(EventError::Refused);
                }
                self.cd.push_event(event)?;
                self.set_run_ahead_depth(depth)
                    .map_err(|_| EventError::Refused)
            }
            _ => self.cd.push_event(event),
        }
    }

    fn run_pass(
        &mut self,
        ctl: RunControl,
        phase: ExecutionPhase,
        audio: &mut dyn AudioSink,
        effects: &mut dyn EffectSink,
        from_mirror: bool,
    ) -> RunOutcome {
        let history = self.rewind.as_mut().filter(|_| from_mirror);
        let mirror = history.map(History::recovery);
        self.journal.run_with(
            self.cd.next_index,
            phase,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio,
                effects,
            },
            |frame| self.cd.run_field(ctl, mirror, frame),
        )
    }

    fn predict(&mut self, depth: NonZeroU8) -> Option<Request> {
        let mut state = self.prediction.take().unwrap_or_else(|| {
            Box::new(Prediction {
                slot: None,
                capture: Capture::new(),
                output: MdOutput::default(),
            })
        });
        let mut packet = None;
        // One hidden field starts at the confirmed cut, so its recovery point is
        // that cut too, and one slot serves both. A further field starts at a
        // hidden cut, which the mirror must not hold (ADR-0071 M1). Nothing may
        // write the machine between this save and the hidden run: such a write
        // would enter the confirmed cut. This session takes no cheats.
        let from_mirror = depth.get() == 1 && self.rewind.is_some();
        if from_mirror {
            state.slot = None;
        }
        let history = self.rewind.as_mut().filter(|_| from_mirror);
        let slot = match history {
            Some(history) => history.recovery(),
            None => state.slot.get_or_insert_with(|| self.cd.system.slot()),
        };
        if self.cd.system.save(slot).is_ok() {
            let index = self.cd.next_index;
            let field_info = self.cd.field_info;
            mem::swap(&mut self.cd.capture, &mut state.capture);
            mem::swap(&mut self.cd.staging.output, &mut state.output);
            // The MD driver can suspend diagnostics and stop on a debugger
            // field pause. The PAC session exposes neither control. The journal
            // still separates each speculative pass, with Discard as its sink.
            for lead in 1..=depth.get() {
                let ctl = RunControl {
                    video: lead == depth.get(),
                    audio: false,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Speculative,
                };
                if self.run_pass(ctl, ctl.phase, &mut Discard, &mut Discard, from_mirror)
                    != RunOutcome::FrameDone
                {
                    break;
                }
                packet = self.take_mld_request();
            }
            let confirmed = match &mut state.slot {
                Some(slot) => slot,
                None => self.rewind.as_mut().expect("the history").recovery(),
            };
            let restored = self.cd.system.load(confirmed);
            restored.expect("retained PAC Slot");
            self.cd.next_index = index;
            self.cd.field_info = field_info;
            self.cd.staging.partial = None;
            self.journal.discard();
            mem::swap(&mut self.cd.capture, &mut state.capture);
            mem::swap(&mut self.cd.staging.output, &mut state.output);
        }
        self.prediction = Some(state);
        packet
    }
}

struct Discard;
impl AudioSink for Discard {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}
impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}

impl CoreSession for MldSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        self.cd.info()
    }
    fn caps(&self) -> &SessionCaps {
        self.cd.caps()
    }
    fn av_info(&self) -> AvInfo {
        self.cd.av_info()
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self.cd.options()
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        Some(self)
    }
    fn memory(&self) -> &dyn MemoryMap {
        self.cd.memory()
    }
    fn levels(&self) -> Option<&[Level]> {
        self.cd.levels()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if self.claim.is_some() && !integrity::final_presentation(&self.cd.settings, &event.kind) {
            return Err(EventError::Refused);
        }
        let presentation = integrity::final_presentation(&self.cd.settings, &event.kind);
        self.apply_input(event)?;
        self.cd.integrity_gate.cold_boot_invalidated |= !presentation;
        Ok(())
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        if self.claim.is_some() {
            let result = self.run_claim_pass(ctl, out.audio, out.effects);
            if ctl.video {
                if result == RunOutcome::FrameDone {
                    self.prefetch();
                }
                out.video = self
                    .output()
                    .frame()
                    .map_or(VideoOut::None, VideoOut::Software);
            }
            return result;
        }

        let retained = ctl.phase == ExecutionPhase::Retained;
        if retained && self.rewind.as_ref().is_some_and(History::is_empty) {
            // Without this cut there is no way back to a load. A cut that
            // cannot be saved leaves the history empty.
            let _ = self.capture_rewind();
        }
        let depth = self
            .run_ahead_depth()
            .filter(|_| ctl.video && retained && self.cd.staging.partial.is_none());
        let result = self.run_pass(
            RunControl {
                // Keep the retained picture for a rewind history enabled at
                // this cut, including after headless play or a prediction.
                video: ctl.video || retained,
                ..ctl
            },
            ctl.phase,
            out.audio,
            out.effects,
            retained,
        );
        let mut picture = self.take_mld_request();
        if result == RunOutcome::FrameDone {
            if retained {
                self.remember_field(picture.clone());
            }
            if let Some(depth) = depth {
                picture = self.predict(depth).or(picture);
            }
        }
        if let Some(request) = picture.filter(|_| ctl.video) {
            self.output_mut().publish(request);
            if retained && result == RunOutcome::FrameDone {
                self.prefetch();
            }
            out.video = self
                .output()
                .frame()
                .map_or(VideoOut::None, VideoOut::Software);
        }
        result
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.cd.save_state(ctx, sink)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.cd.check_load()?;
        self.cd.decode_cd_bytes(ctx, src)?;
        self.user_load();
        Ok(())
    }

    fn release_state(&mut self, token: StateToken) {
        self.cd.release_state(token);
    }

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = self.cd.integrity();
        self.report_claim(&mut report);
        report
    }
}

impl PortSet for MldSession {
    fn keyboard_capacity(&self, port: u32) -> usize {
        self.cd.keyboard_capacity(port)
    }
    fn devices(&self, port: u32) -> &[PortDevice] {
        self.cd.devices(port)
    }
    fn device(&self, port: u32) -> Option<u32> {
        self.cd.device(port)
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.claim.is_some() {
            return Err(ControlError::Refused);
        }
        self.cd.set_device(port, device)?;
        self.cd.integrity_gate.cold_boot_invalidated = true;
        Ok(())
    }
}

impl MediaControl for MldSession {
    fn ejected(&self) -> bool {
        self.cd.ejected()
    }
    fn image_count(&self) -> u32 {
        self.cd.image_count()
    }
    fn image_index(&self) -> u32 {
        self.cd.image_index()
    }
    fn set_ejected(&mut self, open: bool) -> Result<(), ControlError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::DiscEjected(open),
        })
        .map_err(|_| ControlError::Refused)
    }
    fn set_image_index(&mut self, side: u32) -> Result<(), ControlError> {
        if side > self.image_count() {
            return Err(ControlError::Invalid);
        }
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::DiscIndex(side),
        })
        .map_err(|_| ControlError::Refused)
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 native session (ADR-0036 §§2, 4, 6–8).

use alloc::{boxed::Box, collections::VecDeque, sync::Arc, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU16, NonZeroU64};
use top_core::{
    Inspect, Play, ProbeEvent, Scratch, Slot, System, TableKind,
    a5200::{
        A5200, A5200ArmedOutput, A5200Field, A5200FileTools, COLOUR_TICKS, Config, Controller,
        Device, Error, FirmwareRole, Input, Machine, TICKS_PER_SECOND, prelude::*,
    },
    av,
    cartridge::a5200::{Provenance, Resolution},
};
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, DebugError, EventError,
    ExecutionPhase, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap,
    Level, MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet,
    PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
};

use crate::{
    Capture, FrameDigests, IntegrityClaim, NativeSession, SessionSystem, Surface,
    system::{SAMPLE_RATE, stopped},
};
use present::Picture;
#[cfg(test)]
pub(crate) use present::colour;
pub(crate) use present::{matrix, signal, uncorrected};

mod debug;
pub(crate) mod display_list;
pub(crate) mod dma;
mod faults;
pub(crate) mod gtia;
mod keys;
mod memory;
mod movie;
mod observe;
mod palette;
pub(crate) mod pokey;
mod present;
pub(crate) mod rules;
mod state;
mod symbols;
#[cfg(test)]
mod tests;

pub use keys::A5200_KEYPAD;
pub use movie::{A5200_FRAME_CUT, A5200Identity, A5200Movie, A5200Seed};
pub use observe::A5200SharedObserver;
pub use present::{
    A5200_ARTIFACT_KEY, A5200_ASPECT_KEY, A5200_CROP_KEY, A5200_PALETTE_KEY, A5200Artifact,
    A5200Aspect, A5200Crop, A5200Palette, A5200Presentation,
};
pub use state::A5200Checkpoint;

pub type A5200Session = NativeSession<A5200>;
type A5200Inspect = Inspect<A5200SharedObserver>;

const TICK_RATE: NonZeroU64 = NonZeroU64::new(TICKS_PER_SECOND).unwrap();
const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};
const MEMORY: [MemoryDescriptor; 1] = [MemoryDescriptor {
    space: AddressSpace(0),
    start: 0,
    len: 0x4000,
    read_only: true,
    big_endian: false,
}];

#[derive(Default)]
pub struct A5200Settings(A5200Presentation);

impl OptionSet for A5200Settings {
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

pub struct A5200Staging {
    recovery: Slot<Machine>,
    endpoint: Slot<Machine>,
    armed_output: A5200ArmedOutput,
    scratch: Scratch<Machine>,
    file: Option<A5200FileTools>,
    bytes: Vec<u8>,
    hash_scratch: Scratch<Machine>,
    hash_cache: top_core::HashCache,
    partial: Option<(A5200Field, av::FieldPrefix)>,
    picture: Picture,
    ahead: Option<Prediction>,
    rewind: VecDeque<(Time, Slot<Machine>)>,
    rewind_capacity: usize,
    inspect: Option<A5200Inspect>,
    debug_serial: u64,
    symbols: Arc<top_probe::a5200::A5200Symbols>,
    memory: memory::Memory,
    provenance: Provenance,
    catalogued: bool,
    firmware: FirmwareRole,
    seed: A5200Seed,
    ports: [Option<PortDevice>; 4],
    recording: Option<A5200Movie>,
    playback: Option<movie::Playback>,
    ranked_peer: Option<A5200Identity>,
}

struct Prediction {
    depth: NonZeroU8,
    slot: Slot<Machine>,
    capture: Capture,
    picture: Picture,
}

impl SessionSystem for System<A5200> {
    type Composition = A5200;
    type Interval = A5200Field;
    type Staging = A5200Staging;
    type Media = (Provenance, FirmwareRole, A5200Seed, bool);
    type Settings = A5200Settings;

    fn try_install_cheats(
        &mut self,
        staging: &A5200Staging,
        patches: &top_cheats::Patches,
    ) -> Option<top_cheats::Support> {
        if staging.cheats_locked() || !install_patches(self, patches) {
            return None;
        }
        Some(top_cheats::Support::FULL)
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn predict_field(&self) -> Option<(Time, A5200Field)> {
        self.a5200_predict_field()
            .map(|field| (field.target, field))
    }

    fn field_info(&self, _: u64, field: A5200Field) -> av::FieldInfo {
        self.a5200_field_info(field)
            .expect("completed 5200 interval")
    }

    fn audio_position(&self) -> u64 {
        pcm_index(self.cut())
    }

    fn staging(&self, (provenance, firmware, seed, catalogued): Self::Media) -> A5200Staging {
        let (hash_scratch, hash_cache) = self.hash_tools();
        A5200Staging {
            recovery: self.slot(),
            endpoint: self.slot(),
            armed_output: A5200ArmedOutput::default(),
            scratch: self.state_scratch(),
            file: None,
            bytes: Vec::new(),
            hash_scratch,
            hash_cache,
            partial: None,
            picture: Picture::default(),
            ahead: None,
            rewind: VecDeque::new(),
            rewind_capacity: 0,
            inspect: None,
            debug_serial: 1,
            symbols: Arc::default(),
            memory: memory::Memory::default(),
            provenance,
            catalogued,
            firmware,
            seed,
            ports: core::array::from_fn(|port| {
                let (id, label) = match self.a5200_device(u8::try_from(port).unwrap_or_default()) {
                    Device::Disconnected => return None,
                    Device::Cx52 => (1, "CX52 Controller"),
                    Device::Trackball => (2, "CX53 Trak-Ball"),
                    Device::Wico => (3, "Wico Command Control"),
                    Device::Masterplay => (4, "Masterplay Interface"),
                };
                Some(PortDevice {
                    id,
                    label: label.into(),
                })
            }),
            recording: None,
            playback: None,
            ranked_peer: None,
        }
    }

    fn surface_digest(
        staging: &A5200Staging,
        _: &Surface,
        _: crate::DacProfile,
    ) -> crate::SurfaceDigest {
        staging.picture.digest()
    }

    fn play(
        &mut self,
        target: Time,
        staging: &mut A5200Staging,
        video: &mut impl av::FrameSink,
        audio: &mut impl av::AudioSink,
    ) -> Result<(), StopReason> {
        let output = &mut av::AvSink { video, audio };
        if let Some(inspect) = &mut staging.inspect
            && inspect.obs.enabled()
        {
            inspect.stopping = inspect.obs.stopping();
            if !inspect.stopping {
                return match self.run_a5200_with_output(
                    inspect,
                    target,
                    &mut staging.recovery,
                    output,
                ) {
                    top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
                    _ => Err(stopped(self.cut(), target)),
                };
            }
            return match self.run_a5200_staged(
                inspect,
                target,
                &mut staging.recovery,
                &mut staging.endpoint,
                output,
                &mut staging.armed_output,
            ) {
                top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
                top_core::RunOutcome::Stopped { cut, stops } => {
                    inspect.resume.replace(&stops);
                    for stop in &stops {
                        if stop.pending {
                            inspect
                                .obs
                                .commit_pending(stop.rule_id, stop.at, stop.occurrence);
                        }
                    }
                    if inspect
                        .obs
                        .step
                        .is_some_and(|step| stops.iter().any(|stop| stop.rule_id == step.id))
                    {
                        inspect.obs.step = None;
                    }
                    Err(StopReason {
                        step_pending: inspect.obs.step.is_some(),
                        stops: stops
                            .iter()
                            .map(|stop| debug::project_stop(self, cut, stop))
                            .collect(),
                        ..stopped(cut, target)
                    })
                }
                _ => Err(stopped(self.cut(), target)),
            };
        }
        if let Some(inspect) = &mut staging.inspect {
            inspect.obs.invalidate_pins();
        }
        match self.run_a5200_with_output(&mut Play, target, &mut staging.recovery, output) {
            top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
            _ => Err(stopped(self.cut(), target)),
        }
    }
}

impl A5200Session {
    /// Cold start from the shared cartridge resolution and an explicit firmware role.
    ///
    /// # Errors
    /// Refuses incompatible firmware, media or board geometry.
    pub fn boot(
        resolved: &Resolution<'_>,
        mut config: Config,
        role: FirmwareRole,
        firmware: Option<&[u8]>,
        seed: A5200Seed,
        instance: NonZeroU64,
    ) -> Result<Self, Error> {
        config.power.seed = seed.value();
        let system = System::a5200_power_on(
            config,
            resolved.scheme,
            resolved.payload,
            role,
            firmware,
            instance,
        )?;
        let staging = Box::new(system.staging((
            resolved.provenance,
            role,
            seed,
            resolved.has_catalogued_scheme(),
        )));
        Ok(Self {
            port_movie: None,
            system,
            staging,
            capture: arena(),
            surface: Surface::new(NonZeroU16::MIN, NonZeroU16::MIN, ratio(4, 3)),
            palette: None,
            profile: crate::video::PLACEHOLDER,
            crop_active: false,
            settings: A5200Settings::default(),
            info: CoreInfo {
                name: "TopEmu Atari 5200".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Atari 5200".into()],
                content_types: vec!["a52".into(), "car".into()],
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
    pub const fn ticks_per_second() -> NonZeroU64 {
        TICK_RATE
    }

    #[must_use]
    pub const fn machine(&self) -> &System<A5200> {
        &self.system
    }

    #[must_use]
    pub fn native_field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.staging.picture.frame(&self.settings.0)
    }

    pub fn set_presentation(&mut self, presentation: A5200Presentation) {
        if self.settings.0 != presentation {
            self.settings.0 = presentation;
            self.staging.picture.info = None;
        }
    }

    #[must_use]
    pub const fn power_on_seed(&self) -> A5200Seed {
        self.staging.seed
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// # Errors
    /// Refuses an unqualified cold entry or a mismatched ranked peer.
    pub fn enter_integrity_claim(
        &mut self,
        claim: IntegrityClaim,
        peer: Option<A5200Identity>,
    ) -> Result<(), DebugError> {
        self.integrity_gate.check_entry(self.cut().edge)?;
        // The resolver records disagreeing header hints for diagnostics.
        // A verified, concrete payload hash supplies the mapper authority.
        if self.integrity_gate.forced
            || self.staging.firmware != FirmwareRole::Stock
            || self.staging.inspect.is_some()
            || self.staging.ahead.is_some()
            || self.staging.recording.is_some()
            || self.staging.playback.is_some()
            || claim == IntegrityClaim::Verify
            || !self.staging.catalogued
            || self.staging.seed.is_user()
        {
            return Err(DebugError::Refused);
        }
        match claim {
            IntegrityClaim::Ranked
                if peer != Some(self.boot_identity().map_err(|_| DebugError::Refused)?) =>
            {
                return Err(DebugError::Refused);
            }
            IntegrityClaim::Hardcore if peer.is_some() => return Err(DebugError::Refused),
            _ => {}
        }
        self.staging.rewind.clear();
        self.staging.rewind_capacity = 0;
        self.staging.ranked_peer = peer;
        self.staging.memory.clear_freezes();
        self.integrity_gate.enter(claim);
        Ok(())
    }

    /// Admit input the host has confirmed for the peer identified at ranked entry.
    ///
    /// # Errors
    /// Refuses a foreign peer, an inactive ranked claim or an invalid input.
    pub fn push_confirmed_peer_event(
        &mut self,
        peer: A5200Identity,
        event: HostEvent,
    ) -> Result<(), EventError> {
        if self.active_integrity_claim() != Some(IntegrityClaim::Ranked)
            || self.staging.ranked_peer != Some(peer)
        {
            return Err(EventError::Refused);
        }
        self.push_event(event)
    }

    pub fn leave_integrity_claim(&mut self) {
        if self.active_integrity_claim() == Some(IntegrityClaim::Verify) {
            self.staging.playback = None;
        }
        self.staging.ranked_peer = None;
        self.integrity_gate.leave();
    }

    /// Attach the shared observer. An address arms an exclusive CPU bus stop.
    ///
    /// # Errors
    /// Refuses an interactive stop under a claim and inspection with run-ahead.
    pub fn inspect(&mut self, collect: bool, address: Option<u16>) -> Result<(), DebugError> {
        if self.staging.ahead.is_some()
            || self.integrity_gate.forced
                && !(self.active_integrity_claim() == Some(IntegrityClaim::Verify)
                    && address.is_none())
        {
            return Err(DebugError::Refused);
        }
        let inspect = self.staging.inspect.get_or_insert_with(|| {
            Inspect::trace(A5200SharedObserver::default(), TableKind::Exact)
        });
        if inspect.obs.stop_address != address {
            inspect.invalidate_history();
        }
        inspect.obs.stop_address = address;
        inspect.obs.collect = collect;
        inspect.stopping = inspect.obs.stopping();
        Ok(())
    }

    pub fn detach_inspect(&mut self) {
        if let Some(mut inspect) = self.staging.inspect.take() {
            self.staging.memory.detach(&mut inspect.obs.memory);
        }
    }

    #[must_use]
    pub fn observer_journal(&self) -> &[ProbeEvent] {
        self.staging
            .inspect
            .as_ref()
            .map_or(&[], |inspect| &inspect.obs.journal)
    }

    /// # Errors
    /// Refuses prediction under a claim, replay or inspection.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) -> Result<(), DebugError> {
        if depth.is_some()
            && (self.integrity_gate.forced
                || self.staging.inspect.is_some()
                || !self.frozen_dram().is_empty()
                || self.staging.playback.is_some())
        {
            return Err(DebugError::Refused);
        }
        self.staging.ahead = depth.map(|depth| Prediction {
            depth,
            slot: self.system.slot(),
            capture: arena(),
            picture: Picture::default(),
        });
        Ok(())
    }

    /// # Errors
    /// Refuses claims, recordings, partial fields and unmapped bank locations.
    pub fn set_patches(&mut self, patches: top_cheats::Patches) -> Result<(), DebugError> {
        if self.integrity_gate.forced || self.staging.cheats_locked() {
            return Err(DebugError::Refused);
        }
        if self.set_cheats(patches) == top_cheats::Support::NONE {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    fn submit(&mut self, at: Time, input: Input) -> Result<(), EventError> {
        let accepted_at = self.cut();
        self.system
            .a5200_input(Some(at), input)
            .map_err(|error| input_error(accepted_at, at, error))?;
        self.record_inputs(accepted_at, at, [input]);
        Ok(())
    }

    fn record_inputs(
        &mut self,
        accepted_at: Time,
        at: Time,
        inputs: impl IntoIterator<Item = Input>,
    ) {
        if let Some(movie) = &mut self.staging.recording {
            for input in inputs {
                movie.record(accepted_at, at, input);
            }
        }
        if accepted_at.edge == 0 {
            self.integrity_gate.invalidate_cold_boot();
        }
    }

    /// Advance inside the current field, retaining its native output prefix.
    ///
    /// # Errors
    /// Refuses a claim, replay, or a target outside the open interval.
    pub fn advance_to(&mut self, target: Time) -> Result<(), StopReason> {
        let cut = self.cut();
        let Some(field) = self
            .staging
            .partial
            .map(|(field, _)| field)
            .or_else(|| self.system.a5200_predict_field())
        else {
            return Err(stopped(cut, cut));
        };
        if self.integrity_gate.forced
            || self.staging.playback.is_some()
            || target.domain != cut.domain
            || target.edge < cut.edge
            || target.edge >= field.target.edge
        {
            return Err(stopped(cut, field.target));
        }
        if target == cut {
            return Ok(());
        }
        self.play_interval(field, target, true)
    }

    fn apply_ram(system: &mut System<A5200>, patches: &top_cheats::Patches) {
        for &patch in patches.ram_writes() {
            if let top_cheats::Patch::RamByte { address, value } = patch {
                let address = u16::try_from(address).expect("validated DRAM address");
                let written = system.a5200_write_dram(address, value);
                debug_assert!(written);
            }
        }
    }

    #[allow(clippy::too_many_lines)] // Each observer brackets the one native run.
    fn play_interval(
        &mut self,
        field: A5200Field,
        target: Time,
        retain: bool,
    ) -> Result<(), StopReason> {
        let previous = self.staging.partial.map(|(_, prefix)| prefix);
        if previous.is_none() {
            self.capture.view = None;
            self.field_info = None;
            self.digests = None;
            if let Some(inspect) = &mut self.staging.inspect {
                inspect.obs.clear_field();
                if !self.cheats.ram_writes().is_empty()
                    && let Some(faults) = &mut inspect.obs.faults
                {
                    faults.forget_ram();
                }
            }
            Self::apply_ram(&mut self.system, &self.cheats);
            if retain {
                self.apply_dram_freezes();
            }
            self.capture.pcm.first = pcm_index(field.start);
            self.capture.pcm.frames.clear();
            self.capture.pcm.complete = true;
        }
        let from = self.cut();
        let staged = &mut *self.staging;
        if let Some(inspect) = &mut staged.inspect
            && inspect.obs.memory.enabled()
        {
            staged.memory.begin(&mut inspect.obs.memory, from);
        }
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        if let Some(prefix) = previous {
            writer.resume(prefix);
        }
        let timing = self
            .staging
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.step)
            .and_then(|step| match step.goal {
                rules::Goal::Timing(at) if at.edge <= target.edge => Some((step, at)),
                _ => None,
            });
        if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.seed_audio(self.system.a5200_mixer());
        }
        let result = self.system.play(
            timing.map_or(target, |(_, at)| at),
            &mut self.staging,
            &mut writer,
            &mut self.capture.pcm,
        );
        self.staging.partial = Some((field, writer.prefix()));
        if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.finish_audio(self.system.cut().edge);
        }
        let cut = self.cut();
        let staged = &mut *self.staging;
        if let Some(inspect) = &mut staged.inspect
            && inspect.obs.memory.enabled()
        {
            let kept = retain
                && (cut != from
                    || result.is_ok()
                    || result
                        .as_ref()
                        .is_err_and(|reason| !reason.stops.is_empty()));
            staged.memory.end(&mut inspect.obs.memory, cut, kept);
        }
        let mut reason = result.err();
        if let Some((step, at)) = timing
            && self.cut() == at
        {
            let stop = reason.get_or_insert_with(|| stopped(at, field.target));
            stop.stops.push(top_host_api::DebugStop {
                source: debug::SALLY,
                at,
                occurrence: 0,
                rule_id: step.id,
                pending: false,
                detail: top_host_api::StopDetail::Step(step.unit),
                location: None,
                activity: None,
            });
            stop.step_pending = false;
            if let Some(inspect) = &mut self.staging.inspect {
                inspect.obs.step = None;
            }
        }
        self.detach_idle_observer();
        let location = |pc: u32| u16::try_from(pc).ok().map(|pc| self.debug_location(pc));
        reason.map_or(Ok(()), |mut reason| {
            reason.field_target = field.target;
            for stop in &mut reason.stops {
                stop.location = match stop.detail {
                    top_host_api::StopDetail::Instruction { pc } => location(pc),
                    top_host_api::StopDetail::Step(_) | top_host_api::StopDetail::Event { .. } => {
                        Some(self.debug_location(self.system.a5200_registers().pc))
                    }
                    _ => None,
                };
            }
            Err(reason)
        })
    }

    fn finish_interval(&mut self, field: A5200Field, video: bool) {
        let Some((_, prefix)) = self.staging.partial.take() else {
            return;
        };
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        writer.resume(prefix);
        let Some(captured) = self.system.a5200_finish_field(field, writer) else {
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
        let info = crate::project_info(captured.info);
        self.capture.projected.clear();
        crate::project(&captured, &mut self.capture.projected);
        self.capture.view = Some((info, captured.spans.len(), captured.codes.len()));
        self.field_info = Some(info);
        self.capture.pcm.complete &= self.capture.pcm.first + self.capture.pcm.frames.len() as u64
            == pcm_index(field.target);
        self.digests = captured
            .digest()
            .zip(self.capture.pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if video {
            self.staging.picture.render(&captured, &self.settings.0);
        } else {
            self.staging.picture.info = None;
        }
    }

    fn predict(&mut self) -> Option<()> {
        let ahead = self.staging.ahead.as_mut()?;
        ahead.picture.info = None;
        self.system.save(&mut ahead.slot).ok()?;
        let result = (|| {
            for _ in 0..ahead.depth.get() {
                let field = self.system.a5200_predict_field()?;
                Self::apply_ram(&mut self.system, &self.cheats);
                let mut writer = av::FieldWriter::new(
                    &mut ahead.capture.lines,
                    &mut ahead.capture.spans,
                    &mut ahead.capture.codes,
                );
                if self.system.run_a5200_with_output(
                    &mut Play,
                    field.target,
                    &mut self.staging.recovery,
                    &mut writer,
                ) != top_core::RunOutcome::Reached(field.target)
                {
                    return None;
                }
                let captured = self.system.a5200_finish_field(field, writer)?;
                if captured.info.complete {
                    ahead.picture.render(&captured, &self.settings.0);
                }
            }
            Some(())
        })();
        self.system
            .load(&mut ahead.slot)
            .expect("private same-instance prediction slot");
        result
    }
}

impl CoreSession for A5200Session {
    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &self.caps
    }
    fn av_info(&self) -> AvInfo {
        let (width, height, aspect) = self.settings.0.geometry();
        AvInfo {
            width,
            height,
            aspect,
            max_width: 456,
            max_height: 262,
            fps: ratio(3_579_545, 59_736),
            sample_rate: ratio(48_000, 1),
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

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        // Picture settings never reach the machine, so they apply during
        // replay and under a claim too.
        if let HostEventKind::Option { key, value } = &ev.kind {
            let mut presentation = self.settings.0.clone();
            if !presentation.set_option(key, value) {
                return Err(EventError::Unsupported);
            }
            self.set_presentation(presentation);
            return Ok(());
        }
        if self.staging.playback.is_some() {
            return Err(EventError::Refused);
        }
        let at = ev.at.unwrap_or_else(|| self.cut());
        let input = match ev.kind {
            HostEventKind::Atari5200(pad) => Input::Controller(Controller {
                port: pad.port,
                axes: pad.axes,
                keys: pad.keys,
                lower_fire: pad.lower_fire,
                upper_fire: pad.upper_fire,
            }),
            HostEventKind::Trackball { port, input } if input.buttons & !3 == 0 => {
                let port = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
                let cut = self.cut();
                let pad = self
                    .system
                    .a5200_trackball_report(
                        at,
                        port,
                        input.delta,
                        [input.buttons & 1 != 0, input.buttons & 2 != 0],
                    )
                    .map_err(|error| input_error(cut, at, error))?;
                self.record_inputs(
                    cut,
                    at,
                    [
                        Input::Controller(pad),
                        Input::Trackball {
                            port,
                            delta: input.delta,
                        },
                    ],
                );
                return Ok(());
            }
            HostEventKind::Reset(ResetKind::Soft) => Input::WarmReset,
            _ => return Err(EventError::Unsupported),
        };
        self.submit(at, input)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let from = self.cut();
        let Some(field) = self
            .staging
            .partial
            .map(|(field, _)| field)
            .or_else(|| self.system.a5200_predict_field())
        else {
            return RunOutcome::Stopped(stopped(from, from));
        };
        let claim = self.active_integrity_claim();
        if self.integrity_gate.forced
            && ctl.phase != ExecutionPhase::Retained
            && !(claim == Some(IntegrityClaim::Verify) && ctl.phase == ExecutionPhase::Replay)
        {
            return RunOutcome::Stopped(stopped(from, field.target));
        }
        let retain = ctl.phase != ExecutionPhase::Speculative;
        if let Err(reason) = self.replay_interval(field, retain) {
            return RunOutcome::Stopped(reason);
        }
        let mut stop = self.play_interval(field, field.target, retain).err();
        if self.cut() != field.target {
            return RunOutcome::Stopped(stop.unwrap_or_else(|| stopped(self.cut(), field.target)));
        }
        if let Some(inspect) = &mut self.staging.inspect
            && let Some(step) = &mut inspect.obs.step
        {
            step.fields = step.fields.saturating_add(1);
            if step.fields >= crate::debug::STEP_FIELDS {
                let reason = stop.get_or_insert_with(|| stopped(field.target, field.target));
                reason.step_pending = false;
                reason.stops.push(top_host_api::DebugStop {
                    source: debug::SALLY,
                    at: field.target,
                    occurrence: 0,
                    rule_id: step.id,
                    pending: false,
                    detail: top_host_api::StopDetail::StepLimit {
                        unit: step.unit,
                        fields: step.fields,
                    },
                    location: None,
                    activity: None,
                });
                inspect.obs.step = None;
            }
        }
        self.detach_idle_observer();
        self.finish_interval(field, ctl.video);
        if ctl.phase == ExecutionPhase::Retained {
            self.remember_rewind();
        }
        if ctl.audio && ctl.phase != ExecutionPhase::Speculative && self.capture.pcm.complete {
            out.audio.push(PcmBatch {
                first: self.capture.pcm.first,
                rate: ratio(48_000, 1),
                // Mute and solo replace host playback only.
                frames: self
                    .staging
                    .inspect
                    .as_ref()
                    .and_then(|inspect| inspect.obs.monitor.as_ref())
                    .and_then(|monitor| {
                        monitor.remixed(self.capture.pcm.first, self.capture.pcm.frames.len())
                    })
                    .unwrap_or(&self.capture.pcm.frames),
            });
        }
        if ctl.video && ctl.phase != ExecutionPhase::Speculative {
            if ctl.phase == ExecutionPhase::Retained
                && self.predict().is_some()
                && let Some(frame) = self
                    .staging
                    .ahead
                    .as_ref()
                    .and_then(|a| a.picture.frame(&self.settings.0))
            {
                out.video = VideoOut::Software(frame);
            } else {
                out.video = self
                    .retained_picture()
                    .map_or(VideoOut::None, VideoOut::Software);
            }
        }
        stop.map_or(RunOutcome::FrameDone, |mut stop| {
            stop.field_finalized = true;
            RunOutcome::Stopped(stop)
        })
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(self.save_bytes(ctx)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)
    }
    fn release_state(&mut self, _: StateToken) {}
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }
    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport::default();
        for (key, value) in [
            ("firmware", alloc::format!("{:?}", self.staging.firmware)),
            ("resolver", alloc::format!("{:?}", self.staging.provenance)),
            (
                "power_on_seed",
                alloc::format!("{:016x}", self.staging.seed.value()),
            ),
        ] {
            report.options.push((key.into(), value));
        }
        if self.integrity_gate.outside_writes != 0 || !self.cheats.is_empty() {
            report
                .enhancements
                .push(top_host_api::EnhancementClass::MachineAltering);
        }
        report
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.admit_debug().is_ok().then_some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl MemoryMap for A5200Session {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &MEMORY
    }
    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then(|| self.system.a5200_dram())
    }
}

impl PortSet for A5200Session {
    fn devices(&self, port: u32) -> &[PortDevice] {
        self.staging
            .ports
            .get(port as usize)
            .map_or(&[], Option::as_slice)
    }
    fn device(&self, port: u32) -> Option<u32> {
        self.devices(port).first().map(|device| device.id)
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Refused)
        }
    }
}

impl A5200Staging {
    fn cheats_locked(&self) -> bool {
        self.recording.is_some() || self.playback.is_some() || self.partial.is_some()
    }
}

fn install_patches(system: &mut System<A5200>, patches: &top_cheats::Patches) -> bool {
    if patches.validate_for(top_cheats::System::Atari5200).is_err() {
        return false;
    }
    let writes = patches.rom_bytes().iter().map(|&(address, value, _)| {
        let [lo, hi, bank, _] = address.to_le_bytes();
        (u16::from_le_bytes([lo, hi]), bank, value)
    });
    system.a5200_replace_rom_patches(writes)
}

fn arena() -> Capture {
    Capture::with_capacity(263, 526, 263 * 228)
}

fn pcm_index(cut: Time) -> u64 {
    let count =
        (u128::from(cut.edge) * u128::from(SAMPLE_RATE)).div_ceil(u128::from(TICKS_PER_SECOND));
    u64::try_from(count).unwrap_or_default()
}

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

fn input_error(cut: Time, at: Time, error: Error) -> EventError {
    match error {
        Error::InputTime if at.domain == cut.domain && at.edge < cut.edge => EventError::Past,
        Error::QueueFull => EventError::Full,
        _ => EventError::Unsupported,
    }
}

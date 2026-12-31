// SPDX-License-Identifier: MPL-2.0
//! Native session for the composed 32X CD machine.

mod debug;

use alloc::{boxed::Box, collections::BTreeSet, vec, vec::Vec};
use core::{
    cell::Cell,
    convert::Infallible,
    num::{NonZeroU32, NonZeroU64},
};
use top_core::profile::{Hooks, Stage};
use top_core::{
    Apply, CycleStatus, Event, Exec, FieldInterval, Flow, HashCache, InputEvent, Inspect, Observer,
    Play, PortId, ProbeEvent, Rewind, RunOutcome, S32xCd, S32xCdMachine, S32xCdProfile, Scratch,
    Silent, Slot, StateError, SubmitError, System, TableKind, Time,
    av::{AudioSink, FrameSink},
};
use top_host_api::{
    AvInfo, ControlError, CoreSession, EventError, ExecutionPhase, FrameOutputs, HostEvent,
    HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryMap, OptionSet, PcmBatch,
    PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome as HostOutcome, StateContext,
    StateError as HostStateError, StateSink, StateSource, StateToken, VideoOut,
};

use crate::{
    Capture, MdSettings, NativeSession, S32X_VIDEO_VIEW_KEY, S32xLayers, S32xView, Surface,
    history::recovery_point,
    mars_debug::MarsDebugger,
    md::{NoMemory, PCM_RATE, RASTER_ROWS, event_error, md_buttons, md_port},
    persistence::{CdBramSave, PcbBatterySave, SaveRam},
    settings::{APERTURE_KEY, DAC_PROFILE_KEY},
    system::{SessionSystem, cd_outcome, stopped},
};

type Outcome = RunOutcome<Infallible>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum X32CdCapture {
    Off,
    Composite,
    Layers,
}

pub struct X32CdCheckpoint {
    index: u64,
    bytes: Vec<u8>,
}

pub struct Staging {
    /// The recovery point of a run that cannot use the mirror of the history.
    pub(crate) recovery: Option<Box<Slot<S32xCdMachine>>>,
    pub(crate) hash: (Scratch<S32xCdMachine>, HashCache),
    pub(crate) layers: S32xLayers,
    pub(crate) view: S32xView,
    pub(crate) picture: crate::video::MarsPicture,
    pub(crate) native: crate::video::MarsPicture,
    profiling: Option<crate::profile::Callbacks>,
    pub(crate) bram: CdBramSave,
    pub(crate) cartridge_save: Option<SaveRam>,
    pub(crate) pcb: Option<PcbBatterySave>,
    /// The disc in the tray at power-on.
    pub(crate) boot_disc: Option<u32>,
    pub(crate) states: crate::state::X32CdStates,
    fired_video_hacks: u16,
    mutations: crate::debug::mutation::MutationLog,
    pub(crate) debugger: Option<MarsDebugger<S32xCdMachine, true>>,
    disc_files: crate::mdcd::debug::cdc::DiscFiles,
    spaces: Vec<(top_host_api::AddressSpace, &'static str)>,
    pending_pcb: BTreeSet<usize>,
    pub(crate) prefix: Option<(FieldInterval, top_core::av::FieldPrefix, bool)>,
}

impl Staging {
    pub(crate) fn new(system: &System<S32xCd>) -> Self {
        Self {
            recovery: None,
            hash: system.hash_tools(),
            layers: S32xLayers::default(),
            view: S32xView::default(),
            picture: crate::video::MarsPicture::default(),
            native: crate::video::MarsPicture::default(),
            profiling: None,
            bram: CdBramSave::new(system.export_cd_bram(), system.cd_bram_generation(), true),
            cartridge_save: (!system.export_save().is_empty())
                .then(|| SaveRam::new(system.export_save())),
            pcb: system
                .x32cd_pcb_battery()
                .map(PcbBatterySave::starting_with)
                .or_else(|| {
                    system
                        .x32cd_pro_battery()
                        .map(|_| PcbBatterySave::default())
                }),
            boot_disc: system.x32cd_media().1,
            states: crate::state::X32CdStates::default(),
            fired_video_hacks: 0,
            mutations: crate::debug::mutation::MutationLog::default(),
            debugger: (system.x32cd_profile() == S32xCdProfile::Exact).then(MarsDebugger::default),
            disc_files: crate::mdcd::debug::cdc::DiscFiles::default(),
            spaces: debug::spaces(system),
            pending_pcb: BTreeSet::new(),
            prefix: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct X32CdAv {
    pub md: Option<u64>,
    pub mars: Option<u64>,
    pub composite: Option<u64>,
    pub pcm: Option<u64>,
    pub samples: usize,
}

#[derive(Debug, Eq, PartialEq)]
pub struct X32CdField {
    pub start: Time,
    pub end: Time,
    pub av: Option<X32CdAv>,
    pub sh_retired: [u64; 2],
    pub decoded_lbas: Vec<i32>,
    pub dreq_dma_read_bytes: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub enum X32CdRunError {
    NoField(Time),
    InvalidSplit {
        at: Time,
        start: Time,
        end: Time,
    },
    Stopped {
        cut: Time,
        target: Time,
        outcome: Box<Outcome>,
    },
    LostDiagnostics(u64),
}

/// Count the committed SH DMAC reads at the DREQ0 data port.
#[derive(Clone, Copy, Default)]
struct DreqReads(u64);

impl Observer for DreqReads {
    type Reason = Infallible;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_core::bus_probes::NONE;

    fn event(&mut self, master: u8, event: &Event) {
        if System::<S32xCd>::x32cd_is_sh_dma(master)
            && let Event::Cycle {
                addr, kind, status, ..
            } = *event
            && addr & !0x2000_0000 == 0x4012
            && !kind.is_write()
            && status == CycleStatus::Ok
        {
            self.0 += 2;
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

impl Rewind for DreqReads {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        *self
    }
    fn rewind(&mut self, mark: &Self) {
        *self = *mark;
    }
}

// Direct SH turns have no serial cycle stream. Count committed FIFO
// pops without installing an observer or changing the execution table.
#[derive(Clone, Copy)]
struct PlayReads<'a, H = ()> {
    dreq: Option<&'a Cell<DreqReads>>,
    hooks: H,
}
impl<H: Hooks> Hooks for PlayReads<'_, H> {
    type Guard = H::Guard;
    const SPLIT_SH: bool = true;
    fn scope(self, stage: Stage) -> H::Guard {
        self.hooks.scope(stage)
    }
    fn work(self, stage: Stage, count: u64) {
        if stage == Stage::XDevices
            && let Some(dreq) = self.dreq
        {
            dreq.set(DreqReads(dreq.get().0 + count));
        }
        self.hooks.work(stage, count);
    }
}

// Keep the event stream disabled, but lend the counter to RunMark so
// recovery restores the count at the start of this particular split.
impl<H: Hooks> Observer for PlayReads<'_, H> {
    type Reason = Infallible;
    const ENABLED: bool = false;
    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

impl<H: Hooks> Rewind for PlayReads<'_, H> {
    type Mark = DreqReads;
    fn mark(&mut self) -> DreqReads {
        self.dreq.map_or_else(DreqReads::default, Cell::get)
    }
    fn rewind(&mut self, mark: &DreqReads) {
        if let Some(dreq) = self.dreq {
            dreq.set(*mark);
        }
    }
}

impl<'a, H: Hooks> Exec for PlayReads<'a, H> {
    type Obs = Self;
    const STEPPED: bool = false;
    fn observer(&mut self) -> Option<&mut Self> {
        self.dreq.is_some().then_some(self)
    }
    fn hooks(&self) -> impl Hooks + use<'a, H> {
        *self
    }
    fn table_kind(&self) -> TableKind {
        Play.table_kind()
    }
    fn steps(&self) -> NonZeroU32 {
        Play.steps()
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
}

#[test]
fn play_reads_replay_counts_only_the_retained_prefix() {
    let count = Cell::new(DreqReads(4));
    let mut exec = PlayReads {
        dreq: Some(&count),
        hooks: (),
    };
    let mark = exec.observer().unwrap().mark();
    exec.hooks().work(Stage::XDevices, 8);
    exec.observer().unwrap().rewind(&mark);
    exec.hooks().work(Stage::XDevices, 2);
    assert_eq!(count.get().0, 6);
}

macro_rules! with_profile {
    ($system:expr, $dreq:expr, |$exec:ident| $run:expr) => {{
        match ($system.x32cd_profile(), $dreq) {
            (S32xCdProfile::Exact, Some(dreq)) => {
                let mut inspect = Inspect::trace(*dreq, TableKind::Exact);
                let $exec = &mut inspect;
                let result = $run;
                *dreq = inspect.obs;
                result
            }
            (S32xCdProfile::Exact, None) => {
                let $exec = &mut Inspect::trace(Silent, TableKind::Exact);
                $run
            }
            (S32xCdProfile::Play, Some(dreq)) => {
                let $exec = &mut PlayReads {
                    dreq: Some(Cell::from_mut(dreq)),
                    hooks: (),
                };
                $run
            }
            (S32xCdProfile::Play, None) => {
                let $exec = &mut Play;
                $run
            }
        }
    }};
}

pub(crate) fn run_to(
    system: &mut System<S32xCd>,
    target: Time,
    recovery: &mut Slot<S32xCdMachine>,
    video: &mut impl FrameSink,
    audio: &mut impl AudioSink,
) -> Outcome {
    with_profile!(system, None::<&mut DreqReads>, |exec| system
        .run_32xcd_video(exec, target, recovery, video, audio, None)
        .0)
}

fn run_silent_parts<X: Exec<Obs: Rewind>>(
    system: &mut System<S32xCd>,
    exec: &mut X,
    recovery: &mut Slot<S32xCdMachine>,
    splits: &[Time],
    end: Time,
) -> (RunOutcome<<X::Obs as Observer>::Reason>, bool) {
    for cut in splits.iter().copied().chain([end]) {
        let outcome = system.run_until(exec, cut, recovery);
        if !matches!(outcome, RunOutcome::Reached(t) if t == cut) {
            return (outcome, false);
        }
    }
    (RunOutcome::Reached(end), false)
}

impl NativeSession<S32xCd> {
    /// The program and ordered discs of this assembly, independent of tray state.
    #[must_use]
    pub fn cd_mounts(&self) -> top_core::CdMounts<'_> {
        self.system.cd_mounts()
    }

    /// Create a session from an admitted machine.
    #[must_use]
    pub fn new_x32cd(system: System<S32xCd>) -> Self {
        let settings = MdSettings::from_x32cd(&system);
        Self::configured_x32cd(system, settings)
    }

    pub(crate) fn configured_x32cd(mut system: System<S32xCd>, mut settings: MdSettings) -> Self {
        settings.remove_m68k_clock();
        system.set_audio_mix(settings.audio_mix());
        system.set_board_filter(settings.board_filter());
        let crop_active = settings.value(APERTURE_KEY) == Some("active");
        let mut surface = Surface::md();
        surface.release_pixels();
        let probe = !system.has_graphics_board();
        Self {
            staging: Box::new(system.staging(())),
            system,
            port_movie: None,
            capture: Capture::new(),
            surface,
            palette: None,
            profile: settings.dac_profile(),
            crop_active,
            settings,
            info: top_host_api::CoreInfo {
                name: "TopEmu".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["32xcd".into()],
                content_types: vec!["cue".into(), "iso".into(), "chd".into(), "m3u".into()],
            },
            caps: top_host_api::SessionCaps {
                probe,
                layers: true,
                ..top_host_api::SessionCaps::default()
            },
            integrity_gate: crate::IntegrityGate::default(),
            next_index: 0,
            field_info: None,
            digests: None,
            cheats: top_cheats::Patches::new(),
        }
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        crate::mdcd::cd_ticks_per_second(self.system.x32cd_board().pal)
    }

    #[must_use]
    pub fn active_video_lines(&self) -> u16 {
        self.system.video_active_area().1
    }

    #[must_use]
    pub fn frame(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.field_info
            .as_ref()
            .map(|info| self.staging.picture.frame(info))
    }

    /// Whether this cartridge has a live PRO graphics accelerator.
    #[must_use]
    pub fn has_graphics_board(&self) -> bool {
        self.system.has_graphics_board()
    }

    /// Install host profiling callbacks for Play fields.
    pub fn set_profiling(&mut self, hooks: Option<crate::profile::Callbacks>) {
        self.staging.profiling = hooks;
    }

    #[must_use]
    pub const fn x32cd_identity(&self) -> ([u8; 16], [u8; 32]) {
        self.system.x32cd_identity()
    }

    /// # Errors
    /// Propagates an incompatible hash layout or a provisional cut.
    pub fn x32cd_state_hash(&mut self) -> Result<u64, StateError> {
        self.system
            .state_hash(&mut self.staging.hash.0, &mut self.staging.hash.1)
    }

    /// Save a Positional checkpoint and the next host field index.
    ///
    /// # Errors
    /// Refuses a provisional or unencodable cut.
    pub fn x32cd_checkpoint(&mut self) -> Result<X32CdCheckpoint, StateError> {
        let mut bytes = vec![0; self.system.x32cd_positional_len()];
        self.system
            .encode_x32cd(&mut bytes, &mut self.staging.hash.0)?;
        Ok(X32CdCheckpoint {
            index: self.next_index,
            bytes,
        })
    }

    /// Restore a compatible checkpoint in this session or another of the same identity.
    ///
    /// # Errors
    /// Refuses an incompatible identity or an invalid machine cut.
    pub fn restore_x32cd_checkpoint(
        &mut self,
        checkpoint: &X32CdCheckpoint,
    ) -> Result<(), StateError> {
        self.stage_live_pcb_battery();
        self.system
            .decode_x32cd(&checkpoint.bytes, &mut self.staging.hash.0)?;
        self.next_index = checkpoint.index;
        self.clear_rewind();
        self.discard_x32cd_output();
        Ok(())
    }

    pub(crate) fn discard_x32cd_output(&mut self) {
        // Direct checkpoint restores also run while the integrity gate
        // is closed. Keep the board paired with the forced VA3 mix.
        self.system.set_board_filter(if self.integrity_gate.forced {
            top_core::MdBoardFilter::COMMON
        } else {
            self.settings.board_filter()
        });
        if let Some(debug) = &mut self.staging.debugger {
            debug.reset_timeline();
            debug.cdc.reset_timeline(self.system.cut());
            debug.chains.reset_timeline(self.system.cut());
        }
        self.staging.prefix = None;
        self.staging.pending_pcb.clear();
        self.staging.layers = S32xLayers::default();
        self.staging.fired_video_hacks = 0;
        self.capture.view = None;
        self.surface.clear();
        self.field_info = None;
        self.digests = None;
        let _ = self.system.take_video_hack_firings();
        self.system.drain_x32cd_sector_reads(|_| {});
    }

    #[must_use]
    pub fn fired_hypotheses(&self) -> u32 {
        u32::from(self.staging.fired_video_hacks)
    }

    /// The active ADR-0005 integrity claim, if one is currently held.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<crate::IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// Admit an ADR-0005 integrity claim from a clean cold boot.
    ///
    /// # Errors
    /// Refuses CartFX-HUR boards, fast cartridge ROM hacks, split layer views,
    /// enhanced audio, active cheats, and any timeline tainted since power-on.
    pub fn enter_integrity_claim(
        &mut self,
        claim: crate::IntegrityClaim,
    ) -> Result<(), top_host_api::DebugError> {
        if self.has_graphics_board() {
            return Err(top_host_api::DebugError::IntegrityOption(
                "CartFX-HUR requires Fastest with strict video off.",
            ));
        }
        if self
            .system
            .video_hacks()
            .used(top_core::HackId::X32FastCartridgeRom)
        {
            return Err(top_host_api::DebugError::IntegrityOption(
                "Fast cartridge ROM access requires a new load with the option off.",
            ));
        }
        if self.staging.view != S32xView::Composite {
            return Err(top_host_api::DebugError::IntegrityOption(
                "Split 32X video layer views are unavailable in integrity mode.",
            ));
        }
        if self.settings.enhanced_mix() {
            return Err(top_host_api::DebugError::IntegrityOption(
                "Audio enhancements must be off for an integrity claim.",
            ));
        }
        if !self.cheats.is_empty() {
            return Err(top_host_api::DebugError::IntegrityOption(
                "Cheats must be disabled for an integrity claim.",
            ));
        }
        self.integrity_gate.check_entry(self.cut().edge)?;
        crate::execution::check_session(self, claim)?;
        self.detach_for_integrity();
        self.integrity_gate.enter(claim);
        self.system.set_audio_mix(top_core::MdAudioMix::VA3);
        self.system
            .set_board_filter(top_core::MdBoardFilter::COMMON);
        Ok(())
    }

    /// End the active integrity claim immediately. Re-entering requires a
    /// fresh cold boot so no claim spans a gap.
    pub fn leave_integrity_claim(&mut self) {
        self.integrity_gate.leave();
        self.system.set_audio_mix(self.settings.audio_mix());
        self.system.set_board_filter(self.settings.board_filter());
    }

    fn detach_for_integrity(&mut self) {
        self.disable_rewind();
        self.clear_cheats_for_integrity();
        self.palette = None;
        if let Some(debug) = &mut self.staging.debugger {
            debug.detach();
        }
        self.staging.prefix = None;
        self.staging.layers = S32xLayers::default();
        self.staging.view = S32xView::Composite;
    }

    /// Close or open the integrity gate. An ineligible Exact timeline can
    /// still close the mutation gate without minting a claim.
    ///
    /// # Errors
    /// Cooperative timing requires a cold restart in Accurate.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled {
            if self.local_play_only() {
                return Err(crate::execution::ClaimRefusal::ExactRequired.into());
            }
            if self.integrity_gate.active_claim().is_some() {
                return Ok(());
            }
            if self
                .enter_integrity_claim(crate::IntegrityClaim::Hardcore)
                .is_err()
            {
                self.detach_for_integrity();
                self.integrity_gate.force_without_claim();
                self.system.set_audio_mix(top_core::MdAudioMix::VA3);
                self.system
                    .set_board_filter(top_core::MdBoardFilter::COMMON);
            }
        } else {
            self.leave_integrity_claim();
        }
        Ok(())
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.integrity_gate.forced
    }

    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.integrity_gate.outside_writes
    }

    /// # Errors
    /// Refuses input when the host queue cannot accept it.
    pub fn submit_x32cd_pad(&mut self, port: PortId, pressed: u16) -> Result<(), SubmitError> {
        self.system
            .submit_x32cd_input(port, InputEvent::Pad(pressed))
    }

    pub fn x32cd_media_control(&mut self) -> &mut dyn MediaControl {
        self
    }

    /// Run one predicted field. Optional ordered MD cuts split execution while
    /// the video and PCM sinks retain the complete field.
    ///
    /// # Errors
    /// Reports an invalid split or a committed stop with its last exact cut.
    pub fn run_x32cd_field(
        &mut self,
        splits: &[Time],
        capture: X32CdCapture,
        read_work: bool,
    ) -> Result<X32CdField, X32CdRunError> {
        let start = self.cut();
        let interval = self
            .system
            .predict_field()
            .ok_or(X32CdRunError::NoField(start))?;
        let end = Time::md(interval.end);
        let mut previous = interval.start;
        for &at in splits {
            if at != Time::md(at.edge) || at.edge <= previous || at.edge >= end.edge {
                return Err(X32CdRunError::InvalidSplit { at, start, end });
            }
            previous = at.edge;
        }
        self.stage_live_pcb_battery();
        let sh_before = self.system.sh_retirements();
        self.system.measure_x32cd_sectors(read_work);
        let mut dreq = DreqReads::default();
        let av = self.run_field_parts(
            interval,
            splits,
            capture,
            read_work.then_some(&mut dreq),
            false,
            false,
        );
        self.retain_pcb_writes(false);
        // Diagnostic runs use their own observer and leave a coverage gap.
        if let Some(debug) = &mut self.staging.debugger {
            debug.unobserved(start);
        }
        let av = av.map_err(|outcome| X32CdRunError::Stopped {
            cut: self.cut(),
            target: end,
            outcome: Box::new(outcome),
        })?;
        let mut decoded_lbas = Vec::new();
        let lost = self
            .system
            .drain_x32cd_sector_reads(|lba| decoded_lbas.push(lba));
        if lost != 0 {
            return Err(X32CdRunError::LostDiagnostics(lost));
        }
        let [master, slave] = self.system.sh_retirements();
        self.digests = av.and_then(X32CdAv::digests);
        self.next_index = self.next_index.wrapping_add(1);
        Ok(X32CdField {
            start,
            end,
            av,
            sh_retired: [
                master.wrapping_sub(sh_before[0]),
                slave.wrapping_sub(sh_before[1]),
            ],
            decoded_lbas,
            dreq_dma_read_bytes: dreq.0,
        })
    }

    fn retain_pcb_writes(&mut self, retained: bool) {
        if let Some(save) = &mut self.staging.pcb {
            let written = self.system.take_x32cd_pcb_writes();
            let pro = self.system.take_x32cd_pro_writes();
            if retained {
                save.live.extend(written);
                save.live.extend(pro);
            }
        }
    }

    #[allow(clippy::too_many_lines)] // An Exact field owns the command, prefix and output until publication.
    fn run_exact_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> HostOutcome {
        let start = self.cut();
        let retained = ctl.phase == ExecutionPhase::Retained;
        let prefix = self.staging.prefix.take();
        let Some(interval) = prefix
            .map(|(interval, _, _)| interval)
            .or_else(|| self.system.predict_field())
        else {
            return HostOutcome::Stopped(stopped(start, start));
        };
        let target = Time::md(interval.end);
        if !retained
            || prefix.is_none()
                && self
                    .staging
                    .debugger
                    .as_ref()
                    .is_some_and(MarsDebugger::active)
        {
            self.stage_live_pcb_battery();
        }
        self.capture.view = None;
        self.digests = None;
        let (mut video, pcm, projected) = self.capture.start(
            self.system.audio_position(),
            prefix.map(|(_, prefix, _)| prefix),
            None,
        );
        let debug = self.staging.debugger.as_mut().expect("Exact debugger");
        let layers = ctl.video.then_some(&mut self.staging.layers);
        let recovery = recovery_point(
            &mut self.staging.states.rewind,
            &mut self.staging.recovery,
            &self.system,
            retained,
        );
        let (mut reason, complete) = if debug.active() {
            debug.begin_joint_capture(&self.system, retained);
            let (outcome, complete) = crate::x32_video::debug_x32cd_field(
                &mut self.system,
                debug,
                interval,
                self.next_index,
                recovery,
                &mut video,
                pcm,
                layers,
            );
            debug.commit_joint_capture(&self.system, retained);
            let cut = self.system.cut();
            let reason = match outcome {
                RunOutcome::Stopped { stops, .. } => {
                    self.system
                        .replace_debug_resume(&mut debug.exec.resume, &stops);
                    let mut reason = stopped(cut, target);
                    debug.project_stops(&mut reason, stops);
                    reason
                }
                RunOutcome::DeviceStopped { errors, stops, .. } => {
                    self.system
                        .replace_debug_resume(&mut debug.exec.resume, &stops);
                    let mut reason = crate::md::device_stop(cut, target, errors);
                    debug.project_stops(&mut reason, stops);
                    reason
                }
                outcome => cd_outcome(outcome, cut, target, System::<S32xCd>::x32cd_cd_source())
                    .err()
                    .unwrap_or_else(|| stopped(cut, target)),
            };
            (reason, complete)
        } else {
            debug.exec.obs.writers = None;
            let (outcome, complete) = crate::x32_video::play_s32xcd_field(
                &mut self.system,
                &mut Inspect::trace(Silent, TableKind::Exact),
                Some(interval),
                self.next_index,
                recovery,
                &mut video,
                pcm,
                layers,
                &[],
            );
            let cut = self.system.cut();
            let reason = cd_outcome(outcome, cut, target, System::<S32xCd>::x32cd_cd_source())
                .err()
                .unwrap_or_else(|| stopped(cut, target));
            (reason, complete)
        };
        let finished = self.system.debug_same_instant(self.system.cut(), target);
        let complete =
            complete && prefix.map_or_else(|| interval.starts_at_field_edge(), |(_, _, c)| c);
        if finished {
            debug.finish_field(&mut reason);
        } else {
            reason.step_pending = debug.step_pending();
            self.staging.prefix = Some((interval, video.prefix(), complete));
        }
        let mut info = self.system.field_info(self.next_index, interval);
        info.complete &= finished && complete;
        let composite = video.finish(info);
        pcm.complete &= self.system.audio_position() == pcm.first + pcm.frames.len() as u64;
        if finished {
            self.next_index = self.next_index.wrapping_add(1);
            self.digests = composite
                .digest()
                .zip(pcm.digest())
                .map(|(vid2, aud1)| crate::FrameDigests { vid2, aud1 });
        }
        if ctl.video {
            let info = crate::project(&composite, projected);
            self.capture.view = Some((info, composite.spans.len(), composite.codes.len()));
        }
        if let Some(save) = &mut self.staging.pcb {
            let pages = self.system.take_x32cd_pcb_writes();
            if retained {
                self.staging.pending_pcb.extend(pages);
                if finished {
                    save.live.append(&mut self.staging.pending_pcb);
                }
            }
        }
        if finished {
            self.confirm_x32cd_field(retained);
        }
        self.fill_stop_locations(&mut reason);
        let outcome = if finished && reason.stops.is_empty() && reason.device_errors.is_empty() {
            HostOutcome::FrameDone
        } else {
            HostOutcome::Stopped(reason)
        };
        self.publish_x32cd_frame(ctl, out, finished);
        outcome
    }

    fn confirm_x32cd_field(&mut self, retained: bool) {
        let firings = self.system.take_video_hack_firings();
        if retained {
            if firings.reset {
                self.staging.fired_video_hacks = 0;
            }
            self.staging.fired_video_hacks |= firings.hacks;
            self.confirm_cartridge_save();
            self.staging.bram.confirm(
                self.system.export_cd_bram(),
                self.system.cd_bram_generation(),
            );
        }
    }

    fn publish_x32cd_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
        finished: bool,
    ) {
        if ctl.video {
            self.render_x32cd_view();
            if let Some(frame) = self.frame() {
                out.video = VideoOut::Software(frame);
            }
        }
        let pcm = &self.capture.pcm;
        if finished && ctl.audio && pcm.complete && !pcm.frames.is_empty() {
            out.audio.push(PcmBatch {
                first: pcm.first,
                rate: PCM_RATE,
                frames: &pcm.frames,
            });
        }
    }

    fn run_field_parts(
        &mut self,
        interval: FieldInterval,
        splits: &[Time],
        capture: X32CdCapture,
        dreq: Option<&mut DreqReads>,
        picture: bool,
        confirmed: bool,
    ) -> Result<Option<X32CdAv>, Outcome> {
        let end = Time::md(interval.end);
        let audio_first = self.system.audio_position();
        self.capture.view = None;
        self.digests = None;
        let (mut video, pcm, projected) = self.capture.start(audio_first, None, None);
        let recovery = recovery_point(
            &mut self.staging.states.rewind,
            &mut self.staging.recovery,
            &self.system,
            confirmed,
        );
        macro_rules! run {
            ($exec:expr) => {
                if capture == X32CdCapture::Off {
                    run_silent_parts(&mut self.system, $exec, &mut *recovery, splits, end)
                } else {
                    let layers =
                        (capture == X32CdCapture::Layers).then_some(&mut self.staging.layers);
                    crate::x32_video::play_s32xcd_field(
                        &mut self.system,
                        $exec,
                        Some(interval),
                        self.next_index,
                        &mut *recovery,
                        &mut video,
                        pcm,
                        layers,
                        splits,
                    )
                }
            };
        }
        let (outcome, complete) = if let Some(hooks) = self.staging.profiling
            && self.system.x32cd_profile() == S32xCdProfile::Play
        {
            crate::system::profile_hooks!(hooks, |hooks| {
                run!(&mut PlayReads {
                    dreq: dreq.map(Cell::from_mut),
                    hooks,
                })
            })
        } else {
            with_profile!(self.system, dreq, |exec| run!(exec))
        };
        if outcome != RunOutcome::Reached(end) {
            return Err(outcome);
        }
        if capture == X32CdCapture::Off {
            return Ok(None);
        }
        let mut info = self.system.field_info(self.next_index, interval);
        let composite = video.finish(top_core::av::FieldInfo {
            complete: info.complete && complete,
            ..info
        });
        info.complete &= interval.starts_at_field_edge();
        pcm.complete &= self.system.audio_position() == audio_first + pcm.frames.len() as u64;
        let layers = (!picture && capture == X32CdCapture::Layers)
            .then(|| self.staging.layers.layer_digests())
            .flatten();
        let av = X32CdAv {
            md: layers.map(|[md, _]| md),
            mars: layers.map(|[_, mars]| mars),
            composite: composite.digest(),
            pcm: info.complete.then(|| pcm.digest()).flatten(),
            samples: pcm.frames.len(),
        };
        let view = picture.then(|| {
            let info = crate::project(&composite, projected);
            (info, composite.spans.len(), composite.codes.len())
        });
        self.capture.view = view;
        Ok(Some(av))
    }
}

impl X32CdAv {
    fn digests(self) -> Option<crate::FrameDigests> {
        self.composite
            .zip(self.pcm)
            .map(|(vid2, aud1)| crate::FrameDigests { vid2, aud1 })
    }
}

fn cooperative_report() -> top_host_api::ExecutionReport {
    let (version, parameters) = S32xCdProfile::CONTRACT;
    crate::execution::fast_report("32xcd-play", version, parameters)
}

impl CoreSession for NativeSession<S32xCd> {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(match self.system.x32cd_profile() {
            S32xCdProfile::Exact => top_host_api::ExecutionReport::EXACT,
            S32xCdProfile::Play => cooperative_report(),
        })
    }

    fn local_play_only(&self) -> bool {
        self.system.x32cd_profile() != S32xCdProfile::Exact
    }

    fn lighter_execution(&self) -> Option<top_host_api::ExecutionAlternative> {
        (self.system.x32cd_profile() == S32xCdProfile::Exact && !self.system.x32cd_strict_video())
            .then(|| {
                crate::execution::fast_alternative(
                    cooperative_report(),
                    &["execution-fast-note-x32cd"],
                )
            })
    }

    fn info(&self) -> &top_host_api::CoreInfo {
        &self.info
    }

    fn caps(&self) -> &top_host_api::SessionCaps {
        &self.caps
    }

    fn av_info(&self) -> AvInfo {
        let lines = if self.system.x32cd_board().pal {
            313
        } else {
            262
        };
        let panes = u32::try_from(self.staging.view.panes()).unwrap();
        let aspect = self.surface.aspect();
        AvInfo {
            width: self.surface.width() * panes,
            height: self.surface.height(),
            max_width: 3 * u32::from(crate::system::LINE_TICKS / 6),
            max_height: u32::from(RASTER_ROWS) * 2,
            aspect: Ratio {
                numerator: aspect.numerator * u64::from(panes),
                ..aspect
            },
            fps: Ratio {
                numerator: self.ticks_per_second().get() / 3,
                denominator: NonZeroU64::new(3420 * lines).unwrap(),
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
        Some(self)
    }

    fn memory(&self) -> &dyn MemoryMap {
        &NoMemory
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        if let Some(at) = ev.at
            && at != self.cut()
        {
            return Err(EventError::Unsupported);
        }
        match ev.kind {
            HostEventKind::Pad { port, buttons } => {
                let port = md_port(port)?;
                let buttons = md_buttons(buttons);
                if self
                    .system
                    .pad_buttons(port)
                    .is_none_or(|held| held == buttons)
                {
                    return Ok(());
                }
                self.submit_x32cd_pad(port, buttons).map_err(event_error)
            }
            kind if crate::md::is_port_input(&kind) => {
                if let Some((port, event)) = crate::md::peripheral_input(&kind, self)? {
                    self.system
                        .submit_x32cd_input(port, event)
                        .map_err(event_error)?;
                }
                Ok(())
            }
            HostEventKind::Gun {
                port,
                secondary,
                input,
            } => {
                if port != 1
                    || !matches!(
                        self.system.accessory(PortId::Two),
                        top_core::Accessory::Menacer | top_core::Accessory::Justifier
                    )
                {
                    return Ok(());
                }
                self.system
                    .submit_x32cd_input(
                        PortId::Two,
                        InputEvent::Gun {
                            secondary,
                            input: top_core::GunInput {
                                x: input.x,
                                y: input.y,
                                offscreen: input.offscreen,
                                buttons: input.buttons,
                            },
                        },
                    )
                    .map_err(event_error)
            }
            HostEventKind::DiscEjected(open) => self.set_ejected(open).map_err(cd_control_error),
            HostEventKind::DiscIndex(index) => {
                self.set_image_index(index).map_err(cd_control_error)
            }
            HostEventKind::Reset(kind) => self.reset(kind),
            HostEventKind::Option { key, value } if key == S32X_VIDEO_VIEW_KEY => {
                let view = S32xView::parse(&value).ok_or(EventError::Unsupported)?;
                if self.integrity_gate.forced && view != S32xView::Composite {
                    return Err(EventError::Refused);
                }
                self.set_video_view(view);
                Ok(())
            }
            HostEventKind::Option { key, value } => {
                let option = self
                    .settings
                    .definition(&key)
                    .ok_or(EventError::Unsupported)?;
                if !option.allowed_in_integrity_mode() {
                    self.integrity_gate.check()?;
                }
                if option.takes_effect_on_load {
                    return Err(EventError::Refused);
                }
                if crate::settings::PAD_KEYS.contains(&key.as_str()) {
                    return crate::settings::apply_port_option(
                        self,
                        crate::settings::md_port_choice(&key, &value),
                    );
                }
                self.settings.update_live(&key, &value)?;
                if self.settings.is_audio_option(&key) {
                    self.system.set_audio_mix(self.settings.audio_mix());
                    self.system.set_board_filter(self.settings.board_filter());
                } else if key == APERTURE_KEY {
                    self.crop_active = value == "active";
                } else if key == DAC_PROFILE_KEY {
                    self.profile = self.settings.dac_profile();
                    self.surface.clear();
                    self.field_info = None;
                }
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> HostOutcome {
        self.apply_cheats_at_cut();
        out.video = VideoOut::None;
        self.staging.native.info = None;
        self.field_info = None;
        if self.integrity_gate.check().is_ok() && self.staging.debugger.is_some() {
            return self.run_exact_frame(ctl, out);
        }
        let Some(interval) = self.system.predict_field() else {
            return HostOutcome::Stopped(stopped(self.cut(), self.cut()));
        };
        let retained = ctl.phase == ExecutionPhase::Retained;
        if !retained && self.system.has_graphics_board() {
            return HostOutcome::Stopped(stopped(self.cut(), self.cut()));
        }
        if !retained {
            self.stage_live_pcb_battery();
        }
        let capture = if ctl.video {
            X32CdCapture::Layers
        } else {
            X32CdCapture::Composite
        };
        let av = self.run_field_parts(interval, &[], capture, None, ctl.video, retained);
        self.retain_pcb_writes(retained);
        let av = match av {
            Ok(av) => av,
            Err(outcome) => {
                let stop = cd_outcome(
                    outcome,
                    self.cut(),
                    Time::md(interval.end),
                    System::<S32xCd>::x32cd_cd_source(),
                )
                .unwrap_err();
                return HostOutcome::Stopped(stop);
            }
        };
        self.digests = av.and_then(X32CdAv::digests);
        self.next_index = self.next_index.wrapping_add(1);
        self.confirm_x32cd_field(retained);
        self.publish_x32cd_frame(ctl, out, true);
        HostOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, HostStateError> {
        if ctx == StateContext::Netplay && self.local_play_only() {
            return Err(HostStateError::Refused);
        }
        self.save_x32cd_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), HostStateError> {
        if ctx == StateContext::Netplay && self.local_play_only() {
            return Err(HostStateError::Refused);
        }
        self.load_x32cd_bytes(ctx, src)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        if kind != ResetKind::Soft {
            return Err(EventError::Unsupported);
        }
        self.system.submit_soft_reset().map_err(event_error)?;
        if let Some(debug) = &mut self.staging.debugger {
            debug.clear_search();
            debug.chains.disturbed();
        }
        Ok(())
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = self.settings.integrity(
            self.profile.id,
            self.system.video_hacks(),
            false,
            self.integrity_gate.forced,
        );
        if self.integrity_gate.outside_writes != 0 || self.has_graphics_board() {
            report
                .enhancements
                .push(top_host_api::EnhancementClass::MachineAltering);
        }
        if let Some(model) = self.system.accelerator() {
            report
                .options
                .push(("cartridge_board".into(), model.into()));
        }
        report
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.admit_x32cd_inspection().ok()?;
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        if self.integrity_gate.forced {
            return None;
        }
        self.field_info.as_ref()?;
        Some(&mut self.staging.layers)
    }
}

fn cd_control_error(error: ControlError) -> EventError {
    match error {
        ControlError::Refused => EventError::Refused,
        ControlError::Invalid | ControlError::Unsupported => EventError::Unsupported,
    }
}

impl MediaControl for NativeSession<S32xCd> {
    fn ejected(&self) -> bool {
        self.system.x32cd_media().0
    }

    fn image_count(&self) -> u32 {
        self.system.x32cd_media().2
    }

    fn image_index(&self) -> u32 {
        let (_, selected, count) = self.system.x32cd_media();
        selected.unwrap_or(count)
    }

    fn set_ejected(&mut self, open: bool) -> Result<(), ControlError> {
        let before = self.system.x32cd_media();
        self.system.set_x32cd_tray(open);
        self.disc_changed(before);
        Ok(())
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        let count = self.image_count();
        if index > count {
            return Err(ControlError::Invalid);
        }
        let before = self.system.x32cd_media();
        self.system
            .select_x32cd_disc((index < count).then_some(index))
            .map_err(|_| ControlError::Refused)?;
        self.disc_changed(before);
        Ok(())
    }
}

impl NativeSession<S32xCd> {
    /// A sector number may name another disc from here on, unless the drive
    /// was already in the state asked for.
    fn disc_changed(&mut self, before: (bool, Option<u32>, u32)) {
        if self.system.x32cd_media() == before {
            return;
        }
        if let Some(debug) = &mut self.staging.debugger {
            debug.chains.disturbed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::NonZeroU64;
    use top_core::{
        Board, CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, CdTrack, S32xCdFirmware,
        S32xFirmware,
    };
    use top_host_api::{AudioSink as HostAudioSink, Effect, EffectSink};

    mod cdc_disc;
    mod cdl;
    mod rewind;

    fn session() -> NativeSession<S32xCd> {
        with_discs(CdRegion::Usa, [7, 8])
    }

    fn with_discs(region: CdRegion, members: [u8; 2]) -> NativeSession<S32xCd> {
        // MOVE.W $A15100,D0; BRA.S *. REN reads 1 before ADEN.
        with_program(
            region,
            members,
            &[0x30, 0x39, 0, 0xa1, 0x51, 0, 0x60, 0xfe],
            None,
        )
    }

    fn with_program(
        region: CdRegion,
        members: [u8; 2],
        program: &[u8],
        pcb: Option<top_core::PcbConfig>,
    ) -> NativeSession<S32xCd> {
        with_profile_program(
            region,
            members,
            program,
            pcb,
            S32xCdProfile::Play,
            top_core::MdOptions::default(),
        )
    }

    fn with_profile_program(
        region: CdRegion,
        members: [u8; 2],
        program: &[u8],
        pcb: Option<top_core::PcbConfig>,
        profile: S32xCdProfile,
        options: top_core::MdOptions,
    ) -> NativeSession<S32xCd> {
        let mut cd = vec![0; top_core::CD_BIOS_LEN];
        cd[..8].copy_from_slice(&0xff_ff00_0000_0200_u64.to_be_bytes());
        cd[0x200..0x200 + program.len()].copy_from_slice(program);
        let mut master = Box::new([0; 2048]);
        let mut slave = Box::new([0; 1024]);
        if profile == S32xCdProfile::Exact {
            let boot = [
                0, 0, 0, 16, 6, 3, 0xff, 0, // Reset PC, SP.
                0, 0, 0, 16, 6, 3, 0xff, 0, 0x70, 1, 0xaf, 0xfd, 0,
                9, // ADD #1,R0; BRA back; NOP.
            ];
            master[..boot.len()].copy_from_slice(&boot);
            slave[..boot.len()].copy_from_slice(&boot);
        }
        let firmware = S32xCdFirmware {
            cd: CdBios::new(
                cd.into_boxed_slice(),
                region,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            )
            .unwrap(),
            adapter: S32xFirmware {
                overlay: Box::new([0; 256]),
                master,
                slave,
            },
        };
        let toc = CdToc::try_new(
            Box::new([CdTrack {
                start: 0,
                index_one: 150,
                data: true,
            }]),
            151,
        )
        .unwrap();
        let board = Board {
            overseas: region != CdRegion::Japan,
            pal: region == CdRegion::Europe,
            ..Board::EARLY_NTSC
        };
        let discs = members
            .map(|id| toc.clone().with_fingerprint([id; 32]))
            .into();
        let instance = NonZeroU64::MIN;
        let system = if let Some(pcb) = pcb {
            System::<S32xCd>::power_on_32xcd_pcb(
                board,
                options,
                profile,
                firmware,
                discs,
                Some(0),
                instance,
                pcb,
                Box::default(),
            )
        } else {
            System::<S32xCd>::power_on_32xcd_disc_with_profile(
                board,
                options,
                profile,
                firmware,
                discs,
                Some(0),
                instance,
            )
        }
        .unwrap();
        NativeSession::new_x32cd(system)
    }

    /// A Mode 1 cartridge whose board keeps state outside the checkpoint.
    fn graphics_board() -> NativeSession<S32xCd> {
        let firmware = S32xCdFirmware {
            cd: CdBios::new(
                vec![0; top_core::CD_BIOS_LEN].into_boxed_slice(),
                CdRegion::Usa,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            )
            .unwrap(),
            adapter: S32xFirmware {
                overlay: Box::new([0; 256]),
                master: Box::new([0; 2048]),
                slave: Box::new([0; 1024]),
            },
        };
        let system = System::<S32xCd>::power_on_32xcd_pro(
            top_core::S32xCdMode1Config::new(
                Board::EARLY_NTSC,
                top_core::MdOptions::default(),
                S32xCdProfile::Play,
                firmware,
                Vec::new(),
                None,
            ),
            Some(crate::Image::from_raw(vec![0; 0x400].into())),
            Box::default(),
            top_core::ProMount {
                fpga: top_core::ProFpgaModel::CartFxHur,
                ..top_core::ProMount::default()
            },
            None,
            NonZeroU64::MIN,
        )
        .unwrap();
        NativeSession::new_x32cd(system)
    }

    /// The desktop reads `Invalid` as "save needs a picture", which would
    /// send the player to wait for one that never helps.
    #[test]
    fn x32cd_graphics_board_refuses_every_state_as_unsupported() {
        let mut session = graphics_board();
        assert!(session.has_graphics_board() && !session.slot_ready());
        assert!(!session.caps().probe && session.probe().is_none());
        let refused = HostStateError::Unsupported;
        assert_eq!(session.save_slot("slot"), Err(refused));
        assert_eq!(session.load_slot(&[]), Err(refused));
        assert_eq!(session.undo_load(), Err(refused));
        let mut file = crate::state::Buffer(Vec::new());
        assert_eq!(
            session.save_state(StateContext::File, &mut file),
            Err(refused)
        );
        assert!(file.0.is_empty());
        assert_eq!(
            session.load_state(StateContext::File, StateSource::Bytes(&[])),
            Err(refused)
        );
    }

    #[derive(Default)]
    struct Sink(usize);
    impl HostAudioSink for Sink {
        fn push(&mut self, batch: PcmBatch<'_>) {
            self.0 += batch.frames.len();
        }
    }
    impl EffectSink for Sink {
        fn stage(&mut self, _: Effect) {}
    }

    fn picture(session: &mut NativeSession<S32xCd>, audio: &mut Sink, phase: ExecutionPhase) {
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Sink::default(),
        };
        assert_eq!(
            session.run_frame(
                RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase
                },
                &mut output
            ),
            HostOutcome::FrameDone
        );
        assert!(matches!(output.video, VideoOut::Software(_)));
    }

    fn debugger_program() -> Vec<u8> {
        [
            0x33fc_u16, 1, 0x00a1, 0x5100, // Enable MARS.
            0x33fc, 3, 0x00a1, 0x5100, // Release both SH CPUs.
            0x33fc, 0x100, 0x00a1, 0x1100, // Request the Z80 bus.
            0x33fc, 0x100, 0x00a1, 0x1200, // Release Z80 reset.
            0x33fc, 0, 0x00a1, 0x1100, // Release the Z80 bus.
            0x13fc, 2, 0x00a1, 0x2001, // Request the Sub bus.
            0x23fc, 7, 0xfff0, 0x0002, 0, // Sub reset stack.
            0x23fc, 0, 8, 0x0002, 4, // Sub reset PC.
            0x23fc, 0x7001, 0x60fc, 0x0002, 8, // MOVEQ #1,D0; BRA back.
            0x13fc, 1, 0x00a1, 0x2001, // Release the Sub CPU.
            0x7001, 0x60fc, // Main loop.
        ]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect()
    }

    fn exact(program: &[u8]) -> NativeSession<S32xCd> {
        with_profile_program(
            CdRegion::Usa,
            [7, 8],
            program,
            None,
            S32xCdProfile::Exact,
            top_core::MdOptions::default(),
        )
    }

    fn debug_frame(session: &mut NativeSession<S32xCd>) -> HostOutcome {
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Sink::default(),
                effects: &mut Sink::default(),
            },
        )
    }

    #[test]
    fn five_cpu_scopes_keep_identical_addresses_separate() {
        use top_probe::symbols::{QualifiedSymbols, SymbolFormat};

        let mut live = exact(&debugger_program());
        let cut = live.cut();
        let probe = live.probe().unwrap();
        let cpus = probe.trace_cpus();
        probe
            .set_cdl_logging(Some(top_host_api::CdlConfig { cpus }))
            .unwrap();
        let view = probe.physical_evidence().unwrap().read().unwrap();
        let md = probe.md_ext().unwrap();
        let mut symbols = QualifiedSymbols::default();
        let sources = [
            (crate::M68K, "Main", 9),
            (crate::Z80, "Sound", 4),
            (crate::SUB_68K, "Sub", 10),
            (crate::SH_MASTER, "Master", 20),
            (crate::SH_SLAVE, "Slave", 21),
        ];
        for (cpu, name, store) in sources {
            let scope = md.md_symbol_scope(cpu, 4).unwrap();
            assert_eq!(scope.cpu(), Some(cpu));
            assert_eq!(scope.plane().store.0, store);
            assert!(view.planes().contains(&scope.plane()));
            assert!(view.producers().iter().any(|producer| {
                producer.id == scope.plane().producer && producer.source == Some(cpu)
            }));
            symbols
                .load(
                    scope,
                    SymbolFormat::Map,
                    "fixture",
                    &alloc::format!("4 {name}"),
                )
                .unwrap();
        }
        for (cpu, name, _) in sources {
            let scope = md.md_symbol_scope(cpu, 4).unwrap();
            let at = scope.at(4).unwrap();
            assert_eq!(symbols.lookup(name, Some(scope)), Some(at));
            assert_eq!(symbols.aliases(at)[0].name.as_ref(), name);
        }
        for pc in [0xa1_2000, 0xa1_5100] {
            assert_eq!(
                md.md_symbol_scope(crate::M68K, pc).unwrap().plane().store,
                top_probe::md::PORTS
            );
        }
        assert_eq!(live.cut(), cut);
    }

    #[test]
    fn x32cd_sound_ram_uses_inspection_on_both_profiles() {
        use top_host_api::{DebugError, MdProbeExt};

        let mut serial = exact(&debugger_program());
        for live in [&mut session(), &mut serial] {
            let cut = live.cut();
            let probe = live.probe().unwrap();
            let (at, ram) = probe.md_ext().unwrap().md_sound_ram().unwrap();
            assert_eq!((at, ram.len()), (cut, 8192));
            assert!(probe.md_ext_mut().is_some());
            assert_eq!(live.cut(), cut);
        }
        serial.set_integrity_mode(true).unwrap();
        assert!(serial.md_ext().is_none());
        assert!(serial.md_ext_mut().is_none());
        assert_eq!(serial.md_sound_ram(), Err(DebugError::Refused));
    }

    #[test]
    fn x32cd_debugger_steps_five_sources_and_preserves_a_split_field() {
        use top_host_api::{StepUnit, StopDetail};
        let program = debugger_program();
        let mut stepped = exact(&program);
        let mut plain = exact(&program);
        for session in [&mut stepped, &mut plain] {
            assert_eq!(debug_frame(session), HostOutcome::FrameDone);
        }
        assert!(stepped.caps().probe);
        let cpus = stepped.probe().unwrap().cpus().to_vec();
        assert_eq!(
            cpus.iter().map(|cpu| cpu.source).collect::<Vec<_>>(),
            [
                crate::M68K,
                crate::Z80,
                crate::SH_MASTER,
                crate::SH_SLAVE,
                crate::SUB_68K
            ]
        );
        let mut target = None;
        for cpu in cpus {
            let probe = stepped.probe().unwrap();
            let regs = probe.registers(cpu.source).unwrap();
            assert!(regs.iter().any(|reg| reg.name == "PC"), "{}", cpu.name);
            let location = probe.location(cpu.source).unwrap();
            assert!(!location.bytes.is_empty());
            let listing = probe.listing(cpu.source, location.pc, 1).unwrap();
            assert_eq!(listing[0].pc, location.pc);
            assert_eq!(
                probe.disassemble(cpu.source, location.pc, &location.bytes),
                Some(listing[0].text.clone())
            );
            let unit = StepUnit::Instruction { master: cpu.source };
            let id = probe.step(unit).unwrap();
            let HostOutcome::Stopped(reason) = debug_frame(&mut stepped) else {
                panic!("{} did not step", cpu.name);
            };
            assert_eq!(
                (reason.stops[0].source, reason.stops[0].rule_id),
                (cpu.source, id)
            );
            assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
            assert!(!reason.step_pending && !reason.field_finalized);
            assert_eq!(
                *target.get_or_insert(reason.field_target),
                reason.field_target
            );
            assert!(!stepped.slot_ready());
        }
        assert_eq!(debug_frame(&mut stepped), HostOutcome::FrameDone);
        assert_eq!(debug_frame(&mut plain), HostOutcome::FrameDone);
        assert_eq!(stepped.cut(), target.unwrap());
        assert_eq!(
            stepped.x32cd_state_hash().unwrap(),
            plain.x32cd_state_hash().unwrap()
        );
        assert!(stepped.digests().is_some());
        assert_eq!(stepped.digests(), plain.digests());
    }

    #[test]
    fn x32cd_physical_prg_edits_are_atomic_and_gated() {
        let mut live = exact(&debugger_program());
        let cut = live.cut();
        crate::mdcd::debug::tests::check_prg_edits(&mut live, cut);
        assert_eq!(live.cut(), cut);
        assert_eq!(live.outside_writes(), 2);
        let mut claimed = exact(&debugger_program());
        claimed
            .enter_integrity_claim(crate::IntegrityClaim::Hardcore)
            .unwrap();
        assert_eq!(
            top_host_api::Probe::write_bytes(
                &mut claimed,
                debug::PRG_RAM_SPACE,
                0x1a668,
                &[1],
                cut
            ),
            Err(top_host_api::DebugError::Refused)
        );
        assert_eq!(claimed.outside_writes(), 0);
    }

    #[test]
    fn x32cd_debugger_peeks_storage_and_refuses_ports_without_mutation() {
        use crate::debug::{M68K_SPACE, Z80_SPACE};
        use top_host_api::DebugError;
        let mut session = exact(&debugger_program());
        assert_eq!(debug_frame(&mut session), HostOutcome::FrameDone);
        let hash = session.x32cd_state_hash().unwrap();
        let cut = session.cut();
        let probe = session.probe().unwrap();
        assert!(
            !probe
                .address_spaces()
                .iter()
                .any(|&(id, _)| id == debug::ROM_SPACE)
        );
        for (space, addr, expected) in [
            (M68K_SPACE, 0x200, [0x33, 0xfc]),
            (M68K_SPACE, 0xff_0000, [0, 0]),
            (Z80_SPACE, 0, [0, 0]),
            (top_host_api::AddressSpace(3), 16, [0x70, 1]),
            (top_host_api::AddressSpace(4), 16, [0x70, 1]),
            (crate::SUB_68K_SPACE, 8, [0x70, 1]),
            (debug::PRG_RAM_SPACE, 8, [0x70, 1]),
            (crate::WORD_RAM_SPACE, 0, [0, 0]),
        ] {
            let mut out = [0xff; 2];
            probe.peek(space, addr, &mut out).unwrap();
            assert_eq!(out, expected);
        }
        let mut out = [0xff; 2];
        assert_eq!(
            probe.peek(M68K_SPACE, 0xa1_2008, &mut out),
            Err(DebugError::Unavailable)
        );
        assert_eq!(
            probe.peek(crate::SUB_68K_SPACE, 0xff_8008, &mut out),
            Err(DebugError::Unavailable)
        );
        assert_eq!(
            probe.peek(Z80_SPACE, 0xffff, &mut out),
            Err(DebugError::Unavailable)
        );
        assert_eq!(out, [0xff; 2]);
        assert_eq!(session.cut(), cut);
        assert_eq!(session.x32cd_state_hash().unwrap(), hash);
    }

    #[test]
    fn x32cd_debugger_keeps_a_step_pending_at_a_breakpoint_and_field_horizon() {
        use top_host_api::{Rule, RuleSelector, StepUnit};
        let mut session = exact(&[0x60, 0xfe]); // Main loops while the Sub stays in reset.
        let probe = session.probe().unwrap();
        let step_id = probe
            .step(StepUnit::Instruction {
                master: crate::SUB_68K,
            })
            .unwrap();
        let rule = probe
            .set_rule(Rule {
                source: crate::M68K,
                selector: RuleSelector::Instruction { pc: 0x200 },
            })
            .unwrap();
        let HostOutcome::Stopped(stop) = debug_frame(&mut session) else {
            panic!("expected Main breakpoint");
        };
        assert_eq!(stop.stops[0].rule_id, rule);
        assert!(stop.step_pending && !stop.field_finalized);
        session
            .attach_x32cd_debugger()
            .unwrap()
            .clear_rule(rule)
            .unwrap();
        assert_eq!(debug_frame(&mut session), HostOutcome::FrameDone);
        let probe = session.attach_x32cd_debugger().unwrap();
        assert!(probe.armed());
        probe.clear_rule(step_id).unwrap();
        assert!(!probe.armed());
    }

    // Both 68000s repeatedly store and load a word. The Z80 does the same
    // with a byte. Use the same offset on three different CPU buses.
    fn watch_program() -> Vec<u8> {
        let mut code = vec![
            0x33fc_u16, 0x100, 0x00a1, 0x1100, // Request the Z80 bus.
            0x33fc, 0x100, 0x00a1, 0x1200, // Release reset and poll BUSACK.
            0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4,
        ];
        let sound = [0x3e, 0x5a, 0x32, 0, 0x10, 0x3a, 0, 0x10, 0x18, 0xf8];
        for (offset, byte) in (0_u16..).zip(sound) {
            code.extend([0x13fc, byte, 0x00a0, offset]);
        }
        code.extend([0x33fc, 0, 0x00a1, 0x1100, 0x13fc, 2, 0x00a1, 0x2001]);
        let sub = [
            7, 0xfff0, 0, 8, // SP and PC
            0x33fc, 0x5678, 0, 0x1000, 0x3039, 0, 0x1000, 0x60f0,
        ];
        for (offset, word) in (0_u16..).step_by(2).zip(sub) {
            code.extend([0x33fc, word, 2, offset]);
        }
        code.extend([0x13fc, 1, 0x00a1, 0x2001]); // Release the Sub CPU.
        code.extend([0x33fc, 0x1234, 0xff, 0x1000, 0x3039, 0xff, 0x1000, 0x60f0]);
        code.into_iter().flat_map(u16::to_be_bytes).collect()
    }

    #[test]
    fn x32cd_debugger_watches_main_sound_and_sub_without_losing_the_field() {
        use top_host_api::{
            AccessKind, AccessPhase, AccessSpace, DebugError, Rule, RuleAction, RuleSelector,
            StopDetail,
        };
        let program = watch_program();
        let mut session = exact(&program);
        let mut plain = exact(&program);
        for s in [&mut session, &mut plain] {
            assert_eq!(debug_frame(s), HostOutcome::FrameDone);
        }
        for (source, address, value, lanes) in [
            (crate::M68K, 0xff_1000, 0x1234, 3),
            (crate::SUB_68K, 0x1000, 0x5678, 3),
            (crate::Z80, 0x1000, 0x5a, 1),
        ] {
            for kind in [AccessKind::Write, AccessKind::Read] {
                let probe = session.probe().unwrap();
                let cpu = probe
                    .cpus()
                    .iter()
                    .find(|cpu| cpu.source == source)
                    .unwrap();
                let space = AccessSpace::Architectural(cpu.space);
                assert_eq!(
                    probe.ram_write_watch(source),
                    Some((0..=cpu.address_mask(), lanes))
                );
                // Watch only the low byte, but filter on the full transfer.
                let byte = address + u64::from(lanes == 3);
                let watch = |mask| Rule {
                    source,
                    selector: RuleSelector::Access {
                        space,
                        addresses: byte..=byte,
                        kind,
                        lanes: mask,
                        phase: AccessPhase::Post,
                        value: Some(value),
                        status: None,
                        action: RuleAction::Stop,
                    },
                };
                let id = probe.set_rule(watch(1)).unwrap();
                assert_eq!(
                    probe.replace_rule(id, watch(4)),
                    Err(DebugError::InvalidTarget)
                );
                let HostOutcome::Stopped(reason) = debug_frame(&mut session) else {
                    panic!("no {kind:?} for {source:?}");
                };
                assert!(!reason.field_finalized);
                let stop = &reason.stops[0];
                assert_eq!((stop.source, stop.rule_id), (source, id));
                let StopDetail::Access {
                    space: bus,
                    address: at,
                    kind: access,
                    value: data,
                    lanes: mask,
                    ..
                } = stop.detail
                else {
                    panic!("unexpected stop {stop:?}");
                };
                assert_eq!(
                    (bus, at, access, data, mask),
                    (space, address, kind, Some(value), lanes)
                );
                session.probe().unwrap().clear_rule(id).unwrap();
            }
        }
        assert_eq!(debug_frame(&mut session), HostOutcome::FrameDone);
        assert_eq!(debug_frame(&mut plain), HostOutcome::FrameDone);
        assert_eq!(session.cut(), plain.cut());
        assert_eq!(
            session.x32cd_state_hash().unwrap(),
            plain.x32cd_state_hash().unwrap()
        );
        assert_eq!(session.digests(), plain.digests());
    }

    #[test]
    fn x32cd_debugger_queries_a_physical_word_ram_writer() {
        use top_host_api::{LastWriter, StepUnit, WriterOrigin};
        // MOVE.B #$56,$201001; BRA.S *
        let mut session = exact(&[0x13, 0xfc, 0, 0x56, 0, 0x20, 0x10, 1, 0x60, 0xfe]);
        session
            .attach_x32cd_debugger()
            .unwrap()
            .step(StepUnit::Field)
            .unwrap();
        let HostOutcome::Stopped(stop) = debug_frame(&mut session) else {
            panic!("expected field step to finish");
        };
        assert!(stop.field_finalized);
        let probe = session.attach_x32cd_debugger().unwrap();
        let LastWriter::Covered { write, through, .. } =
            probe.last_writer(crate::WORD_RAM_SPACE, 0x1001).unwrap()
        else {
            panic!("expected a retained Main writer");
        };
        assert_eq!(through, stop.cut);
        assert_eq!((write.source, write.value), (crate::M68K, 0x56));
        assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0x200 });
        assert!(matches!(
            probe.last_writer(crate::WORD_RAM_SPACE, 0x1000),
            Ok(LastWriter::UnknownBeforeCoverage { .. })
        ));
    }

    #[test]
    fn x32cd_debugger_attach_refuses_play_without_changing_machine_or_output() {
        use top_host_api::DebugError;
        let mut actual = session();
        let mut reference = session();
        assert_eq!(debug_frame(&mut actual), HostOutcome::FrameDone);
        assert_eq!(debug_frame(&mut reference), HostOutcome::FrameDone);
        let cut = actual.cut();
        let digest = actual.digests();
        let hash = actual.x32cd_state_hash().unwrap();
        assert!(matches!(
            actual.attach_x32cd_debugger(),
            Err(DebugError::Refused)
        ));
        assert!(actual.caps().probe);
        let probe = actual.probe().unwrap();
        assert_eq!(probe.pause(), Ok(cut));
        assert!(!probe.steps_fields());
        assert!(probe.trace_cpus().is_empty());
        assert!(probe.searchable_spaces().is_empty());
        assert!(probe.ram_write_watch(crate::SH_MASTER).is_none());
        for cpu in probe.cpus() {
            assert!(!probe.registers(cpu.source).unwrap().is_empty());
        }
        for space in [debug::SDRAM_SPACE, debug::WORK_RAM_SPACE] {
            let mut out = vec![0xff; 65536];
            probe.peek(space, 0, &mut out).unwrap();
            assert!(out.iter().all(|&byte| byte == 0));
        }
        assert_eq!(
            probe.step(top_host_api::StepUnit::Field),
            Err(DebugError::Refused)
        );
        assert_eq!(
            probe.set_rule(top_host_api::Rule {
                source: crate::M68K,
                selector: top_host_api::RuleSelector::Instruction { pc: 0x200 },
            }),
            Err(DebugError::Refused)
        );
        assert!(!probe.armed());
        assert_eq!(actual.cut(), cut);
        assert_eq!(actual.digests(), digest);
        assert_eq!(actual.x32cd_state_hash().unwrap(), hash);
        assert_eq!(debug_frame(&mut actual), HostOutcome::FrameDone);
        assert_eq!(debug_frame(&mut reference), HostOutcome::FrameDone);
        assert_eq!(
            actual.x32cd_state_hash().unwrap(),
            reference.x32cd_state_hash().unwrap()
        );
        assert_eq!(actual.digests(), reference.digests());
    }

    #[test]
    fn x32cd_slot_restores_disc_bram_and_field_index_and_refuses_other_identities() {
        let mut session = session();
        let mut audio = Sink::default();
        assert!(!session.slot_ready());
        assert_eq!(session.save_slot("power"), Err(HostStateError::Invalid));
        session.set_ejected(true).unwrap();
        session.set_image_index(1).unwrap();
        session.set_ejected(false).unwrap();
        session
            .import_cd_bram(&[0x5a; top_core::CD_BRAM_LEN])
            .unwrap();
        for _ in 0..2 {
            picture(&mut session, &mut audio, ExecutionPhase::Retained);
        }
        assert!(session.slot_ready());
        let slot = session.save_slot("Second disc").unwrap();
        let saved_hash = session.x32cd_state_hash().unwrap();
        let mut directory = crate::Directory::new(128);
        let listed = crate::inspect_slot(&slot, &mut directory).unwrap();
        assert_eq!(listed.label, "Second disc");
        assert_eq!(listed.field + 1, session.next_index);
        assert_eq!(listed.content, session.x32cd_identity().1);
        assert!(!session.integrity().hacks.iter().any(|id| id == "HACK-0019"));

        session.set_ejected(true).unwrap();
        session.set_image_index(0).unwrap();
        session
            .import_cd_bram(&[0x6a; top_core::CD_BRAM_LEN])
            .unwrap();
        picture(&mut session, &mut audio, ExecutionPhase::Retained);
        let before = session.x32cd_state_hash().unwrap();
        session.load_slot(&slot).unwrap();
        assert_eq!(session.x32cd_state_hash().unwrap(), saved_hash);
        assert_eq!(session.image_index(), 1);
        assert!(!session.ejected());
        assert!(!session.slot_ready());
        assert_eq!(session.export_cd_bram()[0], 0x5a);
        assert_eq!(session.next_index, listed.field + 1);
        session.undo_load().unwrap();
        assert_eq!(session.x32cd_state_hash().unwrap(), before);
        assert_eq!(session.image_index(), 0);
        assert!(session.ejected());
        assert_eq!(session.export_cd_bram()[0], 0x6a);

        for (region, discs) in [(CdRegion::Usa, [8, 7]), (CdRegion::Japan, [7, 8])] {
            let mut other = with_discs(region, discs);
            let before = other.x32cd_state_hash().unwrap();
            assert_eq!(other.load_slot(&slot), Err(HostStateError::Incompatible));
            assert_eq!(other.x32cd_state_hash().unwrap(), before);
            assert_eq!(other.image_index(), 0);
        }
    }

    #[test]
    fn x32cd_early_and_refused_changes_do_not_enter_a_port_recording() {
        let mut play = exact(&[0x60, 0xfe]);
        let mut replay = exact(&[0x60, 0xfe]);
        let event = |at, key: &str, value: &str| HostEvent {
            at: Some(at),
            kind: HostEventKind::Option {
                key: key.into(),
                value: value.into(),
            },
        };
        let at = Time::md(210);
        let advance = |session: &mut NativeSession<S32xCd>| {
            let mut exec = Inspect::trace(Silent, TableKind::Exact);
            assert_eq!(
                session
                    .system
                    .run_until(&mut exec, at, &mut session.system.slot()),
                RunOutcome::Reached(at)
            );
        };
        play.begin_port_movie().unwrap();
        assert_eq!(
            play.push_event(event(at, "md_pad_1", "6")),
            Err(EventError::Unsupported)
        );
        advance(&mut play);
        advance(&mut replay);
        for (key, value) in [
            ("md_strict_video", "on"),
            ("md_region", "pal"),
            ("HACK-0011", "on"),
        ] {
            let before = play.x32cd_state_hash().unwrap();
            assert_eq!(
                play.push_event(event(at, key, value)),
                Err(EventError::Refused)
            );
            assert_eq!(play.x32cd_state_hash().unwrap(), before);
        }
        // A retired key is unknown to the session.
        assert_eq!(
            play.push_event(event(at, "HACK-0019", "off")),
            Err(EventError::Unsupported)
        );
        play.set_integrity_mode(true).unwrap();
        assert_eq!(
            play.push_event(event(at, "md_fm_volume", "0")),
            Err(EventError::Refused)
        );
        assert_eq!(play.options().value("md_fm_volume"), Some("100"));
        assert_eq!(play.load_slot(&[]), Err(HostStateError::Refused));
        assert_eq!(play.undo_load(), Err(HostStateError::Refused));
        play.push_event(event(at, "md_aperture", "aperture"))
            .unwrap();
        assert!(!play.crop_active);
        play.push_event(event(at, "md_pad_1", "6")).unwrap();
        play.push_event(event(at, "md_pad_1", "sega-mouse"))
            .unwrap();
        let movie = play.finish_port_movie().unwrap();
        assert_eq!(movie.events.len(), 2);
        assert!(movie.events.iter().all(|change| change.at == at));
        movie.restore_start(&mut replay).unwrap();
        assert_eq!(
            replay.replay_port_change(movie.events[0]),
            Err(ControlError::Invalid)
        );
        advance(&mut replay);
        for change in movie.events {
            replay.replay_port_change(change).unwrap();
        }
        assert_eq!(
            replay.x32cd_state_hash().unwrap(),
            play.x32cd_state_hash().unwrap()
        );
        play.set_integrity_mode(false).unwrap();
        play.push_event(event(at, "md_fm_volume", "0")).unwrap();
        assert_eq!(play.options().value("md_fm_volume"), Some("0"));
    }

    #[test]
    fn x32cd_checkpoint_respects_the_forced_board_until_integrity_ends() {
        use top_core::MdBoardFilter;

        let mut live = exact(&[0x60, 0xfe]);
        live.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: "md_mix_profile".into(),
                value: "cdx".into(),
            },
        })
        .unwrap();
        assert_eq!(live.system.board_filter(), MdBoardFilter::Cdx);
        let cdx = live.x32cd_checkpoint().unwrap();
        live.set_integrity_mode(true).unwrap();
        assert!(live.integrity_mode());
        assert!(live.active_integrity_claim().is_none());
        let reference = live.x32cd_checkpoint().unwrap();
        for checkpoint in [&reference, &cdx] {
            live.restore_x32cd_checkpoint(checkpoint).unwrap();
            assert_eq!(live.system.board_filter(), MdBoardFilter::COMMON);
            assert!(live.integrity().enhancements.is_empty());
        }
        live.set_integrity_mode(false).unwrap();
        assert_eq!(live.system.board_filter(), MdBoardFilter::Cdx);
        live.restore_x32cd_checkpoint(&reference).unwrap();
        assert_eq!(live.system.board_filter(), MdBoardFilter::Cdx);
    }

    #[test]
    fn split_av_and_silent_field_reach_the_same_state() {
        let mut first = session();
        let mut replay = session();
        let mut whole = session();
        let mut silent = session();
        first
            .run_x32cd_field(&[], X32CdCapture::Off, false)
            .unwrap();
        let checkpoint = first.x32cd_checkpoint().unwrap();
        for restored in [&mut replay, &mut whole, &mut silent] {
            restored.restore_x32cd_checkpoint(&checkpoint).unwrap();
        }
        let start = first.cut();
        assert!(matches!(
            first.run_x32cd_field(&[start], X32CdCapture::Layers, false),
            Err(X32CdRunError::InvalidSplit { .. })
        ));
        assert_eq!(first.cut(), start);
        let split = [Time::md(start.edge + 1012), Time::md(start.edge + 20481)];
        let field = first
            .run_x32cd_field(&split, X32CdCapture::Layers, true)
            .unwrap();
        let av = field.av.unwrap();
        assert!(av.composite.is_some() && av.pcm.is_some());
        assert_eq!(
            field,
            replay
                .run_x32cd_field(&split, X32CdCapture::Layers, true)
                .unwrap()
        );
        assert_eq!(
            field,
            whole
                .run_x32cd_field(&[], X32CdCapture::Layers, true)
                .unwrap()
        );
        assert!(
            silent
                .run_x32cd_field(&split, X32CdCapture::Off, false)
                .unwrap()
                .av
                .is_none()
        );
        let hash = first.x32cd_state_hash().unwrap();
        assert_eq!(hash, replay.x32cd_state_hash().unwrap());
        assert_eq!(hash, whole.x32cd_state_hash().unwrap());
        assert_eq!(hash, silent.x32cd_state_hash().unwrap());
    }

    #[test]
    fn x32cd_pcb_battery_tracks_guest_writes_and_leaves_restores_in_memory() {
        let boot = || {
            // MOVE.W #$C9A1,$400000; BRA.S *. No further writes after boot.
            with_program(
                CdRegion::Usa,
                [7, 8],
                &[0x33, 0xfc, 0xc9, 0xa1, 0, 0x40, 0, 0, 0x60, 0xfe],
                Some(top_core::PcbConfig {
                    capacity: top_core::PcbCapacity::Mib4,
                    slot: top_core::PcbSlot::FIRST,
                    write_protected: false,
                }),
            )
        };
        let mut audio = Sink::default();
        let mut session = boot();
        let cold = session.x32cd_checkpoint().unwrap();
        picture(&mut session, &mut audio, ExecutionPhase::Speculative);
        assert!(session.pcb_battery_write().is_none());
        let written = session.x32cd_checkpoint().unwrap();
        let mut other = boot();
        other.restore_x32cd_checkpoint(&written).unwrap();
        picture(&mut other, &mut audio, ExecutionPhase::Retained);
        assert_eq!(
            &other.system.x32cd_pcb_battery().unwrap()[..2],
            &[0xc9, 0xa1]
        );
        assert!(other.pcb_battery_write().is_none());

        other.restore_x32cd_checkpoint(&cold).unwrap();
        picture(&mut other, &mut audio, ExecutionPhase::Retained);
        // Restoring before a flush preserves the last retained guest write.
        other.restore_x32cd_checkpoint(&cold).unwrap();
        assert_eq!(&other.system.x32cd_pcb_battery().unwrap()[..2], &[0xff; 2]);
        let write = other.pcb_battery_write().unwrap();
        assert_eq!(write.pages.len(), 1);
        assert_eq!(write.pages[0].offset, 0);
        assert_eq!(&write.pages[0].bytes[..2], &[0xc9, 0xa1]);
        other.acknowledge_pcb_battery(write.id, crate::WriteAck::Incomplete);
        let retry = other.pcb_battery_write().unwrap();
        assert!(
            retry.pages.is_empty(),
            "the worker retains the failed image"
        );
        other.acknowledge_pcb_battery(retry.id, crate::WriteAck::Complete);
        assert!(other.pcb_battery_write().is_none());
    }

    #[test]
    fn x32cd_bram_only_offers_retained_changes() {
        use crate::WriteAck;

        let mut session = session();
        let mut audio = Sink::default();
        assert!(session.cd_bram_write().is_none());
        let before = session.x32cd_checkpoint().unwrap();
        let changed = [0x6a; top_core::CD_BRAM_LEN];
        session.system.import_cd_bram(&changed).unwrap();
        picture(&mut session, &mut audio, ExecutionPhase::Speculative);
        assert!(session.cd_bram_write().is_none());
        session.restore_x32cd_checkpoint(&before).unwrap();
        picture(&mut session, &mut audio, ExecutionPhase::Retained);
        assert!(session.cd_bram_write().is_none());

        session.system.import_cd_bram(&changed).unwrap();
        picture(&mut session, &mut audio, ExecutionPhase::Retained);
        let write = session.cd_bram_write().unwrap().clone();
        assert!(session.acknowledge_cd_bram(write.id(), WriteAck::Incomplete));
        let retry = session.cd_bram_write().unwrap().clone();
        assert_ne!(retry.id(), write.id());
        assert_eq!(retry.pages(), write.pages());
        assert!(session.acknowledge_cd_bram(retry.id(), WriteAck::Complete));
        assert_eq!(session.persisted_cd_bram(), changed);
        assert!(session.cd_bram_write().is_none());
        assert!(audio.0 > 0);
    }

    #[test]
    fn x32cd_claims_use_boot_options_before_video_filtering() {
        use top_core::{HackId, MdOptions};
        use top_host_api::{DebugError, IntegrityClaim, entry_list};

        fn check_boot(live: &mut NativeSession<S32xCd>, profile: &str) {
            let report = live.integrity();
            let entries = entry_list(live.options().schema(), &report);
            assert!(entries.iter().any(|e| e.id == "HACK-0010" && e.default));
            assert!(
                entries
                    .iter()
                    .any(|e| e.id == crate::X32CD_PROFILE_KEY && e.value == profile)
            );
        }

        check_boot(&mut exact(&[0x60, 0xfe]), "exact");
        check_boot(&mut session(), "play");

        // An actual non-default video option must still refuse an Exact seat.
        let defaults = MdOptions::DEFAULT_HACKS;
        let hack = HackId::DisplayTransition;
        let mut changed = with_profile_program(
            CdRegion::Usa,
            [7, 8],
            &[0x60, 0xfe],
            None,
            S32xCdProfile::Exact,
            MdOptions {
                video_hacks: Some(defaults.with(hack, !defaults.used(hack))),
                ..MdOptions::default()
            },
        );
        let before = changed.x32cd_state_hash().unwrap();
        assert_eq!(
            changed.enter_integrity_claim(IntegrityClaim::Ranked),
            Err(DebugError::IntegrityOption(
                crate::execution::SETTINGS_REFUSED
            ))
        );
        assert_eq!(changed.active_integrity_claim(), None);
        assert_eq!(changed.x32cd_state_hash().unwrap(), before);
    }

    #[test]
    fn x32cd_strict_boot_never_offers_a_cooperative_restart() {
        let strict = with_profile_program(
            CdRegion::Usa,
            [7, 8],
            &[0x60, 0xfe],
            None,
            S32xCdProfile::Exact,
            top_core::MdOptions {
                strict_video: true,
                ..Default::default()
            },
        );
        assert_eq!(
            strict.execution(),
            Some(top_host_api::ExecutionReport::EXACT)
        );
        assert!(strict.lighter_execution().is_none());
    }

    #[test]
    fn x32cd_fast_offer_matches_boot_and_has_no_successor() {
        let serial = exact(&[0x60, 0xfe]);
        let cooperative = session();
        assert_eq!(
            serial.execution(),
            Some(top_host_api::ExecutionReport::EXACT)
        );
        let offer = serial.lighter_execution().unwrap();
        assert_eq!(offer.report.selected, top_host_api::ExecutionProfile::Fast);
        assert_eq!(offer.differences, ["execution-fast-note-x32cd"]);
        assert_eq!(cooperative.execution(), Some(offer.report));
        assert!(cooperative.lighter_execution().is_none());
    }

    #[test]
    fn x32cd_fast_refuses_its_own_movie_checkpoint_and_peer_state() {
        use crate::{port_movie::PortMovie, state::Buffer};

        let mut fast = session();
        let before = fast.x32cd_state_hash().unwrap();
        let mut bytes = Buffer(Vec::new());
        fast.save_state(StateContext::File, &mut bytes).unwrap();
        let movie = PortMovie::new(bytes.0);
        assert_eq!(fast.begin_port_movie(), Err(HostStateError::Refused));
        assert_eq!(movie.restore_start(&mut fast), Err(HostStateError::Refused));
        assert_eq!(
            fast.save_state(StateContext::Netplay, &mut Buffer(Vec::new())),
            Err(HostStateError::Refused)
        );
        assert_eq!(
            fast.load_state(StateContext::Netplay, StateSource::Bytes(&[])),
            Err(HostStateError::Refused)
        );
        assert_eq!(fast.x32cd_state_hash().unwrap(), before);
    }

    #[test]
    fn legacy_x32cd_play_refuses_claims_without_changing_state() {
        use crate::{IntegrityClaim, state::Buffer};
        use top_host_api::DebugError;

        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            let mut play = session();
            assert_eq!(play.execution().unwrap().identity.tag(), "32xcd-play");
            let mut before = Buffer(Vec::new());
            play.save_state(StateContext::File, &mut before).unwrap();
            assert_eq!(
                play.set_integrity_mode(true),
                Err(DebugError::IntegrityOption(
                    crate::execution::EXACT_REQUIRED
                ))
            );
            assert_eq!(
                play.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(
                    crate::execution::EXACT_REQUIRED
                ))
            );
            assert_eq!(play.active_integrity_claim(), None);
            assert!(!play.integrity_mode());
            let mut after = Buffer(Vec::new());
            play.save_state(StateContext::File, &mut after).unwrap();
            assert_eq!(before.0, after.0);
        }
    }

    #[test]
    fn gate_p_conformance_x32cd() {
        use crate::{IntegrityClaim, state::Buffer};
        use top_host_api::DebugError;

        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            let mut s = exact(&[0x60, 0xfe]);
            s.enter_integrity_claim(claim).unwrap();
            assert_eq!(s.active_integrity_claim(), Some(claim));
            assert!(s.integrity_mode());
            assert!(s.layers().is_none());
            let mut saved = Buffer(Vec::new());
            assert_eq!(
                s.save_state(StateContext::File, &mut saved),
                Ok(StateToken::Unmanaged)
            );
            assert_eq!(
                s.load_state(StateContext::File, StateSource::Bytes(&saved.0)),
                Err(HostStateError::Refused)
            );
            assert_eq!(s.load_slot(&saved.0), Err(HostStateError::Refused));
            assert_eq!(s.undo_load(), Err(HostStateError::Refused));
            assert!(matches!(
                s.import_cd_bram(&[7; top_core::CD_BRAM_LEN]),
                Err(DebugError::Refused)
            ));
            assert_eq!(
                s.push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: S32X_VIDEO_VIEW_KEY.into(),
                        value: S32xView::Mars.key().into(),
                    },
                }),
                Err(EventError::Refused)
            );
            assert_eq!(
                s.set_cheats(top_cheats::Patches::from_patches([
                    top_cheats::Patch::RamByte {
                        address: 0xff_0000,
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

        let mut split = exact(&[0x60, 0xfe]);
        split.set_video_view(S32xView::Mars);
        assert!(matches!(
            split.enter_integrity_claim(IntegrityClaim::Hardcore),
            Err(DebugError::IntegrityOption(_))
        ));
        split.set_integrity_mode(true).unwrap();
        assert!(split.integrity_mode());
        assert_eq!(split.active_integrity_claim(), None);

        let mut mode = exact(&[0x60, 0xfe]);
        mode.set_integrity_mode(true).unwrap();
        assert_eq!(
            mode.active_integrity_claim(),
            Some(IntegrityClaim::Hardcore)
        );
        mode.set_integrity_mode(false).unwrap();
        assert_eq!(mode.active_integrity_claim(), None);
        assert_eq!(
            mode.enter_integrity_claim(IntegrityClaim::Hardcore),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
    }

    #[test]
    fn x32cd_memory_search_finds_a_stored_byte_and_ends_with_the_timeline() {
        use top_host_api::{
            DebugError, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
            MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth,
        };

        fn check_cleared(
            s: &mut NativeSession<S32xCd>,
            request: MemorySearchRequest,
            action: impl FnOnce(&mut NativeSession<S32xCd>),
        ) {
            s.attach_x32cd_debugger()
                .unwrap()
                .memory_search_start(request)
                .unwrap();
            action(s);
            assert_eq!(
                s.attach_x32cd_debugger().unwrap().memory_search_page(0, 1),
                Err(DebugError::Unavailable)
            );
        }

        // MOVE.B #$2A,$FF0007.L; BRA.S *
        let mut session = exact(&[0x13, 0xfc, 0x00, 0x2a, 0x00, 0xff, 0x00, 0x07, 0x60, 0xfe]);
        let probe = session.attach_x32cd_debugger().unwrap();
        assert_eq!(
            probe.searchable_spaces(),
            [
                crate::WORD_RAM_SPACE,
                debug::WORK_RAM_SPACE,
                debug::Z80_RAM_SPACE,
                debug::SDRAM_SPACE,
                debug::PRG_RAM_SPACE,
                debug::CD_BRAM_SPACE,
                debug::FRAMEBUFFER_0,
                debug::FRAMEBUFFER_1,
                debug::PALETTE_SPACE,
            ]
        );
        assert_eq!(probe.editable_spaces(), [debug::PRG_RAM_SPACE]);
        for space in probe.searchable_spaces() {
            let mut byte = [0];
            probe.peek(space, 0, &mut byte).unwrap();
        }
        assert_eq!(probe.memory_search_page(0, 1), Err(DebugError::Unavailable));
        let request = MemorySearchRequest {
            space: debug::WORK_RAM_SPACE,
            address: 0,
            len: 0x10,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Byte,
                endian: MemorySearchEndian::Big,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Unknown,
        };
        let bad = MemorySearchRequest {
            space: crate::M68K_SPACE,
            ..request
        };
        assert_eq!(
            probe.memory_search_start(bad),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(probe.memory_search_start(request).unwrap().total, 16);
        assert!(!probe.armed());

        assert_eq!(debug_frame(&mut session), HostOutcome::FrameDone);
        let probe = session.attach_x32cd_debugger().unwrap();
        let refined = probe
            .memory_search_refine(MemorySearchRefinement::Changed)
            .unwrap();
        assert_eq!(refined.total, 1);
        let page = probe.memory_search_page(0, 8).unwrap();
        assert_eq!((page.rows[0].address, page.rows[0].value), (7, 0x2a));
        assert_eq!(
            probe.freeze_memory_search_result(&refined.revision, 7),
            Err(DebugError::Unsupported)
        );
        probe.memory_search_clear().unwrap();
        assert_eq!(probe.memory_search_page(0, 1), Err(DebugError::Unavailable));

        assert_eq!(debug_frame(&mut session), HostOutcome::FrameDone);
        let slot = session.save_slot("search").unwrap();
        check_cleared(&mut session, request, |s| s.load_slot(&slot).unwrap());
        assert!(session.configure_rewind(64 << 20, 10));
        assert_eq!(debug_frame(&mut session), HostOutcome::FrameDone);
        session.capture_rewind().unwrap().unwrap();
        assert_eq!(debug_frame(&mut session), HostOutcome::FrameDone);
        check_cleared(&mut session, request, |s| s.rewind(1).unwrap());
        check_cleared(&mut session, request, |s| {
            s.set_integrity_mode(true).unwrap();
            assert!(s.probe().is_none());
            assert_eq!(Probe::memory_search_page(s, 0, 1), Err(DebugError::Refused));
            s.set_integrity_mode(false).unwrap();
        });
        check_cleared(&mut session, request, |s| s.reset(ResetKind::Soft).unwrap());
    }
}

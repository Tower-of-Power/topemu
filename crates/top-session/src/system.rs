// SPDX-License-Identifier: MPL-2.0
#[cfg(feature = "x32-bench")]
use alloc::vec::Vec;
use top_core::{
    CdBiosIdentity, CdMachine, Composition, FieldInterval, Md, MdCd, MdMachine, MdOutput, Play,
    Slot, System,
    av::{AudioSink, FieldInfo, FrameSink},
};
use top_host_api::{StopReason, Time};

/// Keep the host's measured scheduler interval aligned with the sampled core run.
macro_rules! profiled_play {
    ($hooks:expr, |$exec:ident| $run:expr) => {{
        $crate::system::profile_hooks!($hooks, |hooks| {
            let $exec = &mut top_core::ProfiledPlay(hooks);
            $run
        })
    }};
}
pub(crate) use profiled_play;

macro_rules! profile_hooks {
    ($hooks:expr, |$active:ident| $run:expr) => {{
        use $crate::profile::{Hooks as _, Stage};
        let hooks = $hooks;
        let _core = hooks.scope(Stage::Scheduler);
        if let Some(callbacks) = hooks.sampling {
            let state = top_core::profile::SampleState::new(callbacks);
            let $active = state.hooks();
            let result = $run;
            state.finish();
            result
        } else {
            let $active = hooks;
            $run
        }
    }};
}
pub(crate) use profile_hooks;

/// Fixed mounted-media identity for a Mode 1 session. Set at construction
/// from the imported disc and the validated BIOS; never changes for the
/// life of the session, so state identity can be checked against it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MountedMedia {
    /// Machine, cartridge, firmware and disc identity checked by the state reader.
    pub machine_fingerprint: [u8; 16],
    /// Ordered disc-set digest; a stable explicit empty-set constant for no-disc sessions.
    pub fingerprint: [u8; 32],
    /// Explicit empty disc set; the tray itself is ordinary machine state.
    pub no_disc: bool,
    /// `top-disc-set-v1` digest, independent of the currently inserted member.
    pub media_digest: [u8; 32],
    /// Identity of the validated 128 KiB regional CD BIOS.
    pub bios: CdBiosIdentity,
    /// Playable profile (`msu-md-physical-nonstrict-v15`) or `None` for strict.
    pub profile: Option<&'static str>,
}

/// The frame operations supplied by a native composition.
pub trait SessionSystem {
    type Composition: Composition;
    type Interval: Copy;
    type Staging;
    type Media;
    type Settings: top_host_api::OptionSet;

    fn record_port_change(_: &mut Self::Staging, _: crate::PortChange) {}
    /// Install the session's cheat patches on the ROM read path.
    /// Reports which patch kinds this composition can apply.
    fn install_cheats(&mut self, _: &top_cheats::Patches) -> top_cheats::Support {
        top_cheats::Support::NONE
    }
    /// Try to replace cheats at the current session cut. A refusal keeps
    /// the previously installed set.
    fn try_install_cheats(
        &mut self,
        _: &Self::Staging,
        patches: &top_cheats::Patches,
    ) -> Option<top_cheats::Support> {
        Some(self.install_cheats(patches))
    }
    /// Apply one field of cheat RAM writes at the current cut.
    /// Returns true when guest RAM changed.
    fn apply_cheats_field(&mut self, _: &top_cheats::Patches) -> bool {
        false
    }
    /// RAM cheats just changed memory outside the observed accesses.
    fn cheats_applied(_: &mut Self::Staging, _: &top_cheats::Patches) {}
    fn cut(&self) -> Time;
    fn predict_field(&self) -> Option<(Time, Self::Interval)>;
    fn field_info(&self, index: u64, interval: Self::Interval) -> FieldInfo;
    fn audio_position(&self) -> u64;
    fn using_svp_cartridge_boot(&self) -> bool {
        false
    }
    fn staging(&self, media: Self::Media) -> Self::Staging;
    #[must_use]
    fn surface_digest(
        _: &Self::Staging,
        surface: &crate::Surface,
        _: crate::DacProfile,
    ) -> crate::SurfaceDigest {
        surface.digest()
    }

    /// Runs to the exclusive target, appending to the lent capture sinks.
    ///
    /// # Errors
    /// Returns the cut and reason if execution does not reach the target.
    fn play(
        &mut self,
        target: Time,
        staging: &mut Self::Staging,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> Result<(), StopReason>;
}

// FIELD_MAX is at most 314 × 3420 × 3 ticks. The shortest supported pixel
// is 24 ticks. Allow one extra line record at a cut and a span per pixel.
pub(crate) const LINE_TICKS: u16 = 3420 * 3;
pub(crate) const LINES: usize = 322;
pub(crate) const DOTS: usize = 314 * LINE_TICKS as usize / 24 + 1;
// Even FIELD_MAX at the slower PAL reference clock needs fewer frames.
pub(crate) const PCM: usize = 1_000;
pub(crate) const SAMPLE_RATE: u32 = 48_000;

pub struct MdStaging {
    #[cfg(feature = "x32-bench")]
    pub(crate) benchmark_exact: bool,
    #[cfg(feature = "x32-bench")]
    pub(crate) benchmark_seed: Option<u64>,
    #[cfg(feature = "x32-bench")]
    pub(crate) benchmark_cuts: Vec<(u64, u64)>,
    #[cfg(feature = "x32-structural")]
    pub(crate) census: Option<top_core::structural::CountedPlay>,
    pub(crate) deferred: crate::sealed::DeferredVideo,
    pub(crate) profiling: Option<top_core::profile::Callbacks>,
    pub(crate) run_ahead: Option<crate::run_ahead::RunAhead>,
    pub(crate) states: crate::state::MdStates,
    pub(crate) saves: crate::persistence::SaveRam,
    pub(crate) xband_game_saves: Option<crate::persistence::SaveRam>,
    pub(crate) firmware: crate::MdFirmwareIdentity,
    /// PBC SRAM before a retained field. A resumed field keeps its baseline
    /// across stops. A File load starts a new baseline from the restored cut.
    pub(crate) pbc_save_start: alloc::vec::Vec<u8>,
    pub(crate) debug: crate::debug::DebugState,
    pub(crate) missing_prefix: bool,
    pub(crate) partial: Option<(FieldInterval, top_core::av::FieldPrefix)>,
    pub(crate) recovery: Slot<MdMachine>,
    pub(crate) fired_video_hacks: u32,
    pub(crate) output: MdOutput,
    /// Edges of queued host resets mirrored for the journal's epoch transitions.
    pub(crate) observation_resets: alloc::vec::Vec<Time>,
    /// Absent unless a developer capture was admitted. Play does not read it.
    pub(crate) observation: Option<alloc::boxed::Box<crate::observe::Observation>>,
}

impl MdStaging {
    pub(crate) fn confirm_xband_game_save(&mut self, system: &System<Md>) {
        if let (Some(save), Some(bytes)) = (&mut self.xband_game_saves, system.xband_game_save()) {
            save.confirm(bytes);
        }
    }

    fn next_reset(&self, before: Time) -> (Option<Time>, usize) {
        let reset = self
            .observation_resets
            .first()
            .copied()
            .filter(|r| r.edge < before.edge);
        let count = reset.map_or(0, |edge| {
            self.observation_resets
                .iter()
                .take_while(|r| **r == edge)
                .count()
        });
        (reset, count)
    }

    fn record_hacks(&mut self, system: &mut System<Md>, from: Time) {
        let firings = system.take_video_hack_firings();
        if firings.reset {
            self.fired_video_hacks = 0;
        }
        self.fired_video_hacks |= u32::from(firings.hacks);
        if system.take_xband_offline_firing() {
            self.fired_video_hacks |= top_core::VideoHacks::STRICT
                .with(top_core::HackId::XbandOffline, true)
                .bits();
        }
        if system.cut().edge > from.edge
            && system
                .video_hacks()
                .used(top_core::HackId::SvpClockMultiplier)
        {
            self.fired_video_hacks |= top_core::VideoHacks::STRICT
                .with(top_core::HackId::SvpClockMultiplier, true)
                .bits();
        }
    }

    #[cfg(feature = "x32-bench")]
    fn benchmark_cut(&mut self, system: &mut System<Md>) {
        if self.benchmark_seed.is_some() {
            let (mut scratch, mut cache) = system.hash_tools();
            let hash = system
                .state_hash(&mut scratch, &mut cache)
                .expect("benchmark cut is committed");
            self.benchmark_cuts.push((system.cut().edge, hash));
        }
    }

    pub(crate) fn run_chunks<const CAPTURE: bool>(
        &mut self,
        system: &mut System<Md>,
        target: Time,
        (allowed, retained): (bool, bool),
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        mut next_part: impl FnMut(Time, Time) -> Time,
    ) -> Result<(), StopReason> {
        let conditional = self.debug.has_conditional();
        let mut armed = allowed && retained && self.debug.armed();
        loop {
            let at = system.cut();
            if allowed && self.debug.take_pause() {
                self.debug.cancel_navigation();
                return Err(stopped(at, target));
            }
            let part = next_part(at, target);
            loop {
                let at = system.cut();
                let mut end = part;
                let capture = CAPTURE && allowed && retained;
                let (reset, reset_count) = if (CAPTURE || conditional) && retained {
                    self.next_reset(part)
                } else {
                    (None, 0)
                };
                if let Some(reset) = reset {
                    end.edge = if at.edge < reset.edge {
                        reset.edge
                    } else {
                        reset.edge + 1
                    };
                }
                let old_epoch = (reset == Some(at) && conditional)
                    .then(|| self.debug.conditional.begin_reset());
                if old_epoch.is_some() {
                    armed = allowed && retained && self.debug.armed();
                }
                let collect = allowed && retained && self.debug.collecting();
                let result = if capture || armed || collect {
                    let journal = if capture {
                        self.observation.as_deref_mut()
                    } else {
                        None
                    };
                    let mut run = |journal: Option<&mut crate::Observation>| {
                        self.debug.run(
                            system,
                            end,
                            &mut self.recovery,
                            &mut self.output,
                            journal,
                            video,
                            audio,
                        )
                    };
                    match (reset, journal) {
                        (Some(reset), Some(journal)) if at == reset => {
                            journal.run_reset_edge(reset, reset_count, |j| {
                                let outcome = run(Some(j));
                                (
                                    outcome.as_ref().map_or_else(|stop| stop.cut, |()| end),
                                    outcome,
                                )
                            })
                        }
                        (_, journal) => run(journal),
                    }
                } else {
                    system.play(end, self, video, audio)
                };
                if system.cut() == at
                    && let Some(epoch) = old_epoch
                {
                    self.debug.conditional.restore_epoch(epoch);
                }
                self.record_hacks(system, at);
                if let Some(reset) = reset
                    && system.cut().edge > reset.edge
                {
                    self.observation_resets.drain(..reset_count);
                    if !capture && let Some(j) = self.observation.as_deref_mut() {
                        for _ in 0..reset_count {
                            j.on_reset_at(reset);
                        }
                    }
                }
                result?;
                if end == part {
                    break;
                }
            }
            #[cfg(feature = "x32-bench")]
            self.benchmark_cut(system);
            if part == target {
                if allowed && self.debug.take_field_pause() {
                    self.debug.cancel_navigation();
                    return Err(stopped(target, target));
                }
                return Ok(());
            }
        }
    }
}

impl SessionSystem for System<Md> {
    type Composition = Md;
    type Interval = FieldInterval;
    type Staging = MdStaging;
    type Media = ();
    type Settings = crate::MdSettings;

    fn install_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.set_cheats(patches)
    }

    fn apply_cheats_field(&mut self, patches: &top_cheats::Patches) -> bool {
        self.apply_cheat_ram(patches)
    }

    fn cheats_applied(staging: &mut Self::Staging, patches: &top_cheats::Patches) {
        staging.debug.chains.patched(patches);
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn predict_field(&self) -> Option<(Time, Self::Interval)> {
        let interval = self.predict_field()?;
        Some((Time::md(interval.end), interval))
    }

    fn field_info(&self, index: u64, interval: Self::Interval) -> FieldInfo {
        self.field_info(index, interval)
    }

    fn using_svp_cartridge_boot(&self) -> bool {
        self.using_svp_cartridge_boot()
    }

    fn audio_position(&self) -> u64 {
        self.audio_position()
    }

    fn staging(&self, (): ()) -> Self::Staging {
        MdStaging {
            #[cfg(feature = "x32-bench")]
            benchmark_exact: false,
            #[cfg(feature = "x32-bench")]
            benchmark_seed: None,
            #[cfg(feature = "x32-bench")]
            benchmark_cuts: Vec::new(),
            #[cfg(feature = "x32-structural")]
            census: None,
            deferred: crate::sealed::DeferredVideo::default(),
            profiling: None,
            debug: crate::debug::DebugState::default(),
            missing_prefix: false,
            partial: None,
            run_ahead: None,
            states: crate::state::MdStates::new(self),
            saves: crate::persistence::SaveRam::new(self.export_save().unwrap_or_default()),
            xband_game_saves: self.xband_game_save().map(crate::persistence::SaveRam::new),
            firmware: crate::MdFirmwareIdentity::default(),
            pbc_save_start: alloc::vec::Vec::with_capacity(
                self.pbc_battery_save().map_or(0, |save| save.bytes.len()),
            ),
            recovery: self.slot(),
            fired_video_hacks: 0,
            output: MdOutput::with_capacity(DOTS, DOTS, PCM),
            observation_resets: alloc::vec::Vec::new(),
            observation: None,
        }
    }

    /// Runs to the exclusive target, appending to the lent capture sinks.
    ///
    /// # Errors
    /// Returns the cut and reason if execution does not reach the target.
    fn play(
        &mut self,
        target: Time,
        staging: &mut Self::Staging,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> Result<(), StopReason> {
        use top_core::RunOutcome::{DeviceStopped, Reached};

        #[cfg(feature = "x32-bench")]
        if staging.benchmark_exact {
            let mut exact = top_core::Inspect::trace(top_core::Silent, top_core::TableKind::Exact);
            return match self.run_with_output(
                &mut exact,
                target,
                &mut staging.recovery,
                &mut staging.output,
                video,
                audio,
            ) {
                Reached(cut) if cut == target => Ok(()),
                DeviceStopped { cut, errors, .. } => {
                    Err(super::md::device_stop(cut, target, errors))
                }
                _ => Err(stopped(self.cut(), target)),
            };
        }
        #[cfg(feature = "x32-structural")]
        if let Some(census) = &mut staging.census {
            return match self.run_with_output(
                census,
                target,
                &mut staging.recovery,
                &mut staging.output,
                video,
                audio,
            ) {
                Reached(cut) if cut == target => Ok(()),
                DeviceStopped { cut, errors, .. } => {
                    Err(super::md::device_stop(cut, target, errors))
                }
                _ => Err(stopped(self.cut(), target)),
            };
        }
        let outcome = if let Some(hooks) = staging.profiling {
            profiled_play!(hooks, |exec| self.run_with_output(
                exec,
                target,
                &mut staging.recovery,
                &mut staging.output,
                video,
                audio,
            ))
        } else {
            self.run_with_output(
                &mut Play,
                target,
                &mut staging.recovery,
                &mut staging.output,
                video,
                audio,
            )
        };
        match outcome {
            Reached(cut) if cut == target => Ok(()),
            DeviceStopped { cut, errors, .. } => Err(super::md::device_stop(cut, target, errors)),
            _ => Err(stopped(self.cut(), target)),
        }
    }
}

/// The program's search for a 32X, on its way to the host.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum X32Search {
    #[default]
    None,
    /// Seen, and not reported yet.
    Seen,
    Reported,
}

pub struct MdCdStaging {
    pub(crate) ld: Option<alloc::boxed::Box<crate::mld::Output>>,
    pub(crate) profiling: Option<crate::profile::Callbacks>,
    pub(crate) swap_movie: Option<crate::CdSwapMovie>,
    pub(crate) states: crate::state::CdStates,
    pub(crate) saves: crate::persistence::SaveRam,
    pub(crate) bram: crate::persistence::CdBramSave,
    /// The recovery point of a run that cannot use the mirror of a history.
    pub(crate) recovery: Option<alloc::boxed::Box<Slot<CdMachine>>>,
    pub(crate) output: MdOutput,
    pub(crate) fired_video_hacks: u16,
    pub(crate) x32: X32Search,
    pub(crate) media: MountedMedia,
    pub(crate) partial: Option<(FieldInterval, top_core::av::FieldPrefix)>,
    pub(crate) missing_prefix: bool,
    pub(crate) hd: Option<alloc::boxed::Box<crate::hd::Hd>>,
    /// Picture recovered by a rewind, shown until the next field runs.
    pub(crate) rewound: Option<crate::HostedRewindPicture>,
    pub(crate) debug: Option<alloc::boxed::Box<crate::mdcd::debug::McdDebugger>>,
    pub(crate) disc_files: crate::mdcd::debug::cdc::DiscFiles,
}

impl MdCdStaging {
    fn note_firings(&mut self, firings: top_core::VideoHackFirings) {
        if firings.reset {
            self.fired_video_hacks = 0;
        }
        self.fired_video_hacks |= firings.hacks;
    }

    fn note_x32(&mut self, sought: bool) {
        if sought && self.x32 == X32Search::None {
            self.x32 = X32Search::Seen;
        }
    }
}

impl SessionSystem for System<MdCd> {
    fn record_port_change(staging: &mut Self::Staging, change: crate::PortChange) {
        if let Some(movie) = &mut staging.swap_movie {
            movie.events.push(crate::CdSwapEvent {
                at: change.at,
                swap: crate::CdSwap::Port {
                    port: change.port,
                    device: change.device,
                },
            });
        }
    }

    type Composition = MdCd;
    type Interval = FieldInterval;
    type Staging = MdCdStaging;
    type Media = [u8; 32];
    type Settings = crate::MdSettings;

    fn install_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.set_cheats(patches)
    }

    fn apply_cheats_field(&mut self, patches: &top_cheats::Patches) -> bool {
        self.apply_cheat_ram(patches)
    }

    fn cheats_applied(staging: &mut Self::Staging, patches: &top_cheats::Patches) {
        if let Some(debug) = &mut staging.debug {
            debug.chains.patched(patches);
        }
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn predict_field(&self) -> Option<(Time, Self::Interval)> {
        let interval = self.predict_field()?;
        Some((Time::md(interval.end), interval))
    }

    fn field_info(&self, index: u64, interval: Self::Interval) -> FieldInfo {
        self.field_info(index, interval)
    }

    fn using_svp_cartridge_boot(&self) -> bool {
        self.using_svp_cartridge_boot()
    }

    fn audio_position(&self) -> u64 {
        self.audio_position()
    }

    fn staging(&self, fingerprint: [u8; 32]) -> Self::Staging {
        MdCdStaging {
            ld: (self.cd_board() == top_core::CdBoard::SegaPac).then(alloc::boxed::Box::default),
            profiling: None,
            swap_movie: None,
            states: crate::state::CdStates::new(self),
            saves: crate::persistence::SaveRam::new(self.export_save()),
            bram: crate::persistence::CdBramSave::new(
                self.export_cd_bram(),
                self.cd_bram_generation(),
                true,
            ),
            recovery: None,
            output: MdOutput::with_capacity(DOTS, DOTS, PCM),
            fired_video_hacks: 0,
            x32: X32Search::None,
            media: MountedMedia {
                machine_fingerprint: self.configuration_fingerprint(),
                fingerprint,
                no_disc: self.cd_expansion_base() == 0 && self.cd_disc_count() == 0,
                media_digest: self.cd_media_digest(),
                bios: self.cd_bios_identity(),
                profile: self.cd_profile(),
            },
            partial: None,
            missing_prefix: self.cut() != Time::md(0)
                && self
                    .predict_field()
                    .is_some_and(|p| !p.starts_at_field_edge()),
            hd: None,
            rewound: None,
            debug: None,
            disc_files: crate::mdcd::debug::cdc::DiscFiles::default(),
        }
    }

    fn play(
        &mut self,
        target: Time,
        staging: &mut Self::Staging,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> Result<(), StopReason> {
        play_cd(self, target, staging, None, video, audio)
    }
}

/// Run to `target`. A stop inside an instruction starts again at `mirror`, or at
/// the private slot of the staging without one (ADR-0071 §3.3).
pub(crate) fn play_cd(
    system: &mut System<MdCd>,
    target: Time,
    staging: &mut MdCdStaging,
    mirror: Option<&mut Slot<CdMachine>>,
    video: &mut impl FrameSink,
    audio: &mut impl AudioSink,
) -> Result<(), StopReason> {
    let mut own = staging.recovery.take();
    let recovery = match mirror {
        Some(mirror) => mirror,
        None => own.get_or_insert_with(|| alloc::boxed::Box::new(system.slot())),
    };
    let result = play_cd_from(system, target, staging, recovery, video, audio);
    staging.recovery = own;
    result
}

fn play_cd_from(
    system: &mut System<MdCd>,
    target: Time,
    staging: &mut MdCdStaging,
    recovery: &mut Slot<CdMachine>,
    video: &mut impl FrameSink,
    audio: &mut impl AudioSink,
) -> Result<(), StopReason> {
    if let Some(debug) = &mut staging.debug {
        if debug.active() {
            let result = crate::mdcd::debug::play(system, target, staging, recovery, video, audio);
            staging.note_firings(system.take_video_hack_firings());
            staging.note_x32(system.take_x32_sought());
            return result;
        }
        debug.unobserved();
    }
    macro_rules! run {
        ($exec:expr) => {
            system.run_cd_with_output($exec, target, recovery, &mut staging.output, video, audio)
        };
    }
    let outcome = match (staging.hd.as_deref_mut(), staging.profiling) {
        (Some(hd), Some(hooks)) => profile_hooks!(hooks, |hooks| {
            run!(&mut top_core::Tapped {
                obs: hd.tap(),
                hooks,
            })
        }),
        (Some(hd), None) => run!(&mut top_core::Tapped {
            obs: hd.tap(),
            hooks: (),
        }),
        (None, Some(hooks)) => profiled_play!(hooks, |exec| run!(exec)),
        (None, None) => run!(&mut Play),
    };
    staging.note_firings(system.take_video_hack_firings());
    staging.note_x32(system.take_x32_sought());
    cd_outcome(outcome, system.cut(), target, 3)
}

impl SessionSystem for System<top_core::S32xCd> {
    type Composition = top_core::S32xCd;
    type Interval = FieldInterval;
    type Staging = crate::x32cd::Staging;
    type Media = ();
    type Settings = crate::MdSettings;

    fn install_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.set_cheats(patches)
    }

    fn apply_cheats_field(&mut self, patches: &top_cheats::Patches) -> bool {
        self.apply_cheat_ram(patches)
    }

    fn cheats_applied(staging: &mut Self::Staging, patches: &top_cheats::Patches) {
        if let Some(debug) = &mut staging.debugger {
            debug.chains.patched(patches);
        }
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn predict_field(&self) -> Option<(Time, FieldInterval)> {
        let interval = self.predict_field()?;
        Some((Time::md(interval.end), interval))
    }

    fn field_info(&self, index: u64, interval: FieldInterval) -> FieldInfo {
        self.field_info(index, interval)
    }

    fn audio_position(&self) -> u64 {
        self.audio_position()
    }

    fn staging(&self, (): ()) -> Self::Staging {
        crate::x32cd::Staging::new(self)
    }

    fn surface_digest(
        staging: &Self::Staging,
        _: &crate::Surface,
        profile: crate::DacProfile,
    ) -> crate::SurfaceDigest {
        staging.picture.digest(profile)
    }

    fn play(
        &mut self,
        target: Time,
        staging: &mut Self::Staging,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> Result<(), StopReason> {
        let recovery = staging
            .recovery
            .get_or_insert_with(|| alloc::boxed::Box::new(self.slot()));
        let outcome = crate::x32cd::run_to(self, target, recovery, video, audio);
        cd_outcome(outcome, self.cut(), target, Self::x32cd_cd_source())
    }
}

pub(crate) fn cd_outcome<R>(
    outcome: top_core::RunOutcome<R>,
    current: Time,
    target: Time,
    evidence_source: u8,
) -> Result<(), StopReason> {
    use top_core::RunOutcome::{DeviceStopped, Reached};
    match outcome {
        Reached(cut) if cut == target => Ok(()),
        DeviceStopped { cut, errors, .. } => Err(crate::md::device_stop(cut, target, errors)),
        top_core::RunOutcome::MediaFault { cut, fault } => Err(StopReason {
            device_errors: alloc::vec![top_host_api::DeviceFault {
                source: top_host_api::SourceId::MEDIA,
                code: fault.code,
                diagnostics: alloc::vec![top_host_api::Diagnostic::Media {
                    frame: fault.frame,
                    container: fault.container,
                    path: fault.path,
                    reason: fault.reason,
                }],
            }],
            ..stopped(cut, target)
        }),
        top_core::RunOutcome::UnknownHardware { cut, evidence } => Err(StopReason {
            device_errors: alloc::vec![top_host_api::DeviceFault {
                source: top_host_api::SourceId(u32::from(evidence_source)),
                code: 0,
                diagnostics: alloc::vec![top_host_api::Diagnostic::Evidence(evidence)],
            }],
            ..stopped(cut, target)
        }),
        _ => Err(stopped(current, target)),
    }
}

pub(crate) const fn stopped(cut: Time, target: Time) -> StopReason {
    StopReason {
        cut,
        field_target: target,
        stops: alloc::vec::Vec::new(),
        device_errors: alloc::vec::Vec::new(),
        step_pending: false,
        field_finalized: false,
    }
}

use top_core::sms::{FIELD_TICKS, GgPair, GgPairExt, GgPairMachine, SmsBoard, SmsOutput};

pub(crate) struct PairOutput {
    recovery: Slot<GgPairMachine>,
    seats: [SmsOutput; 2],
}

impl PairOutput {
    pub(crate) fn new(system: &System<GgPair>) -> Self {
        Self {
            recovery: system.slot(),
            seats: core::array::from_fn(|_| SmsOutput::for_board(SmsBoard::GameGear3155378Ntsc)),
        }
    }

    pub(crate) fn openings(&self) -> [Option<(u16, u16, u64)>; 2] {
        self.seats.each_ref().map(SmsOutput::first)
    }

    pub(crate) fn play(
        &mut self,
        system: &mut System<GgPair>,
        target: Time,
        video: [&mut impl FrameSink; 2],
        audio: [&mut impl AudioSink; 2],
    ) -> Result<(), StopReason> {
        match system.run_gg_pair_with_output(
            target,
            &mut self.recovery,
            &mut self.seats,
            video,
            audio,
        ) {
            top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
            top_core::RunOutcome::UnknownHardware { cut, evidence } => Err(StopReason {
                device_errors: alloc::vec![top_host_api::DeviceFault {
                    source: top_host_api::SourceId(0),
                    code: 0,
                    diagnostics: alloc::vec![top_host_api::Diagnostic::Evidence(evidence)],
                }],
                ..stopped(cut, target)
            }),
            _ => Err(stopped(system.cut(), target)),
        }
    }
}

pub(crate) fn pair_interval(cut: Time, origin: u64) -> Option<FieldInfo> {
    let start = cut.edge - (cut.edge - origin) % FIELD_TICKS;
    Some(FieldInfo {
        index: start / FIELD_TICKS,
        start,
        end: start.checked_add(FIELD_TICKS)?,
        complete: start == cut.edge,
        aligned: true,
        parity: top_core::av::Parity::Progressive,
        start_cut: None,
        standard: top_core::av::VideoStandard::Ntsc,
        aperture: top_core::av::Aperture::FullRaster,
    })
}

pub struct S32xStaging<const PEER: bool> {
    pub(crate) execution: top_host_api::ExecutionReport,
    pub(crate) profiling: Option<crate::profile::Callbacks>,
    #[cfg(feature = "x32-bench")]
    pub(crate) benchmark: crate::mars::Benchmark,

    pub(crate) prefix: Option<(FieldInterval, top_core::av::FieldPrefix, bool)>,
    pub(crate) debugger: crate::mars_debug::MarsDebugger<top_core::S32xMachine<false, true, PEER>>,
    pub(crate) states: crate::state::MarsStates<PEER>,
    pub(crate) saves: crate::persistence::SaveRam,
    pub(crate) recovery: Slot<top_core::S32xMachine<false, true, PEER>>,
    pub(crate) layers: Option<crate::S32xLayers>,
    pub(crate) view: crate::S32xView,
    pub(crate) native: crate::video::MarsPicture,
    pub(crate) picture: crate::video::MarsPicture,
}
impl<const PEER: bool> SessionSystem for System<top_core::S32xProfile<false, true, PEER>> {
    type Composition = top_core::S32xProfile<false, true, PEER>;
    type Interval = FieldInterval;
    type Staging = S32xStaging<PEER>;
    type Media = top_host_api::ExecutionReport;
    type Settings = crate::MdSettings;

    fn install_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.set_cheats(patches)
    }

    fn apply_cheats_field(&mut self, patches: &top_cheats::Patches) -> bool {
        self.apply_cheat_ram(patches)
    }

    fn cheats_applied(staging: &mut Self::Staging, patches: &top_cheats::Patches) {
        staging.debugger.chains.patched(patches);
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn predict_field(&self) -> Option<(Time, Self::Interval)> {
        let interval = self.predict_field()?;
        Some((Time::md(interval.end), interval))
    }

    fn field_info(&self, index: u64, interval: Self::Interval) -> FieldInfo {
        self.field_info(index, interval)
    }

    fn audio_position(&self) -> u64 {
        self.audio_position()
    }

    fn surface_digest(
        staging: &Self::Staging,
        _: &crate::Surface,
        profile: crate::DacProfile,
    ) -> crate::SurfaceDigest {
        staging.picture.digest(profile)
    }

    fn staging(&self, execution: Self::Media) -> Self::Staging {
        S32xStaging {
            execution,
            profiling: None,
            #[cfg(feature = "x32-bench")]
            benchmark: crate::mars::Benchmark::default(),
            prefix: None,
            debugger: crate::mars_debug::MarsDebugger::default(),
            states: crate::state::MarsStates::new(self),
            saves: crate::persistence::SaveRam::new(self.export_save()),
            recovery: self.slot(),
            layers: None,
            view: crate::S32xView::Composite,
            native: crate::video::MarsPicture::default(),
            picture: crate::video::MarsPicture::default(),
        }
    }

    fn play(
        &mut self,
        target: Time,
        staging: &mut Self::Staging,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> Result<(), StopReason> {
        match self.run_serial_with_sinks(&mut Play, target, &mut staging.recovery, video, audio) {
            top_core::RunOutcome::Reached(at) if at == target => Ok(()),
            _ => Err(stopped(self.cut(), target)),
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Cartridge 32X field delivery.
use alloc::{boxed::Box, vec};
use core::num::NonZeroU64;
pub use top_host_api::S32xView;

use top_core::{InputEvent, PortId, System};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, DebugError, EventError, Field, FrameOutputs, HostEvent,
    HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryMap, OptionSet, PcmBatch,
    PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext,
    StateError, StateSink, StateSource, StateToken, Time, VideoOut,
};

use crate::{
    Capture, FrameDigests, IntegrityClaim, MdSettings, NativeSession, SessionSystem, Surface,
    md::{NoMemory, PCM_RATE, RASTER_ROWS, event_error, md_buttons, md_port},
    project,
    settings::{APERTURE_KEY, DAC_PROFILE_KEY},
    system::stopped,
};

/// Feature-only controls for the host benchmark; never serialized.
#[cfg(feature = "x32-bench")]
#[derive(Default)]
pub(crate) struct Benchmark {
    #[cfg(feature = "x32-structural")]
    pub counters: Option<top_core::structural::CountedPlay>,
    pub skip_digest: bool,
    pub exact: bool,
    pub profile: Option<crate::profile::Callbacks>,
}

impl<const PEER: bool> NativeSession<top_core::S32xProfile<false, true, PEER>> {
    /// Select diagnostic execution and output controls for the host benchmark.
    ///
    /// # Panics
    /// Panics if `counted` is true without the `x32-structural` feature.
    #[cfg(feature = "x32-bench")]
    pub fn benchmark_configure(&mut self, counted: bool, digest: bool, exact: bool) {
        #[cfg(not(feature = "x32-structural"))]
        assert!(!counted, "build x32-counted for structural counters");
        self.staging.benchmark = Benchmark {
            #[cfg(feature = "x32-structural")]
            counters: counted.then(Default::default),
            skip_digest: !digest,
            exact,
            profile: None,
        };
    }

    #[cfg(feature = "x32-bench")]
    pub fn benchmark_profile(&mut self, hooks: Option<crate::profile::Callbacks>) {
        self.staging.benchmark.profile = hooks;
    }

    #[cfg(feature = "x32-structural")]
    #[must_use]
    pub fn benchmark_counters(&self) -> Option<core::cell::Ref<'_, top_core::structural::Totals>> {
        self.staging
            .benchmark
            .counters
            .as_ref()
            .map(|c| c.0.borrow())
    }

    #[cfg(feature = "x32-bench")]
    #[must_use]
    pub fn benchmark_retirements(&self) -> [u64; 2] {
        self.system.benchmark_retirements()
    }

    #[must_use]
    pub fn settings(&self) -> &MdSettings {
        &self.settings
    }
    #[must_use]
    pub fn is_pal(&self) -> bool {
        self.system.md_board().pal
    }
    #[must_use]
    pub fn save_ram(&self) -> &[u8] {
        self.system.export_save()
    }

    pub fn set_profiling(&mut self, hooks: Option<crate::profile::Callbacks>) {
        self.staging.profiling = hooks;
    }

    /// Give the SH-2s host code for Fastest. No result changes.
    pub fn set_sh2_engines(&mut self, engines: top_core::Sh2Engines) {
        self.system.set_sh2_engines(engines);
    }

    /// The surface policy is independent of machine execution and digests.
    pub fn set_dac_profile(&mut self, profile: crate::DacProfile) {
        self.profile = profile;
        self.surface.clear();
        self.field_info = None;
    }

    pub(crate) fn configured_s32x(
        mut system: System<top_core::S32xProfile<false, true, PEER>>,
        mut settings: MdSettings,
    ) -> Self {
        settings.scope_svp(false);
        settings.remove_m68k_clock();
        let accelerated = system.accelerator().is_some();
        system.set_audio_mix(settings.audio_mix());
        system.set_board_filter(settings.board_filter());
        let mut surface = Surface::md();
        surface.release_pixels();
        let (last, first) = system.video_field_rows(top_host_api::Parity::Progressive);
        surface.set_md_raster_order(last, first);
        let crop_active = settings.value(APERTURE_KEY) == Some("active");
        surface.show_area(system.video_active_area(), crop_active);
        // These firmware constructors use the serial board with strict hardware
        // or the opt-in peer contract (ADR-0012). Freeze the launch choice here.
        // A later inspection or pending setting cannot qualify the cooperative
        // board for a claim (U-0599).
        let execution = if PEER || settings.value("md_strict_video") == Some("on") {
            top_host_api::ExecutionReport::EXACT
        } else {
            cooperative_report(system.behaviour_epoch())
        };
        let probe = !accelerated && execution == top_host_api::ExecutionReport::EXACT;
        Self {
            staging: Box::new(system.staging(execution)),
            system,
            capture: Capture::new(),
            surface,
            palette: None,
            profile: settings.dac_profile(),
            crop_active,
            settings,
            info: CoreInfo {
                name: "TopEmu".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["32x".into()],
                content_types: vec![
                    "bin".into(),
                    "md".into(),
                    "gen".into(),
                    "smd".into(),
                    "32x".into(),
                ],
            },
            caps: SessionCaps {
                probe,
                layers: true,
                timestamped_input: true,
                determinism_claim: !accelerated,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            integrity_gate: crate::IntegrityGate::default(),
            next_index: 0,
            field_info: None,
            digests: None,
            cheats: top_cheats::Patches::new(),
        }
    }

    /// Whether the cartridge has device state outside the checkpoint.
    #[must_use]
    pub fn has_accelerator(&self) -> bool {
        self.system.accelerator().is_some()
    }

    /// Whether this cartridge has a live embedded M92 board.
    #[must_use]
    pub fn live_m92(&self) -> bool {
        self.system.live_m92()
    }

    /// Active 320-dot adapter composite, independent of the presentation view.
    pub fn native_composite(&mut self) -> Option<top_host_api::FrameRef<'_>> {
        let info = self.field_info.as_ref()?;
        if self.staging.native.info.as_ref() != Some(info)
            && !self.staging.native.copy_native(
                &self.staging.picture,
                &mut self.surface,
                self.system.video_active_area(),
                info,
            )
        {
            let field = self.capture.field()?;
            self.staging.native.render_native(
                &mut self.surface,
                self.profile,
                &field,
                self.system.video_active_area(),
                info,
            );
        }
        Some(self.staging.native.frame(info))
    }

    #[must_use]
    pub fn gun_geometry(&self) -> top_host_api::GunGeometry {
        self.surface.gun_geometry(
            &self.system.video_active_area(),
            u16::from(self.video_columns()) * 8,
        )
    }

    /// Last completed picture, including a picture recovered by rewind.
    #[must_use]
    pub fn picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.field_info
            .as_ref()
            .map(|info| self.staging.picture.frame(info))
    }

    /// Last completed picture in the active presentation view, or `None` when
    /// a non-composite view was selected after a field that skipped layer
    /// capture.
    #[must_use]
    pub fn video_view_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        let info = self.field_info.as_ref()?;
        if self.staging.view != S32xView::Composite
            && layers_for_field(self.staging.layers.as_ref(), info).is_none()
        {
            return None;
        }
        Some(self.staging.picture.frame(info))
    }

    pub(crate) fn render_s32x_view(&mut self) {
        let Some(field) = self.capture.field() else {
            return;
        };
        let layers = if self.staging.view == S32xView::Composite {
            None
        } else {
            let Some(layer) = layers_for_field(self.staging.layers.as_ref(), &field.info) else {
                return;
            };
            Some(layer)
        };
        let (last, first) = self.system.video_field_rows(field.info.parity);
        self.surface.set_md_raster_order(last, first);
        self.surface
            .show_area(self.system.video_active_area(), self.crop_active);
        let info = self.field_info.insert(field.info);
        self.staging.picture.render(
            &mut self.surface,
            self.profile,
            &field,
            layers.as_ref(),
            self.staging.view,
            info,
            false,
        );
    }

    #[must_use]
    pub fn reported_adapter_hacks(&self) -> u32 {
        self.system.reported_adapter_hacks()
    }

    /// The active ADR-0005 integrity claim, if one is currently held.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// Admit an ADR-0005 integrity claim from a clean cold boot.
    ///
    /// # Errors
    /// Refuses live PRO boards, fast cartridge ROM hacks, split layer views,
    /// enhanced audio, active cheats, and any timeline tainted since power-on.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if self.has_accelerator() {
            return Err(DebugError::IntegrityOption(
                "Live PRO boards require Fastest with strict video off.",
            ));
        }
        if self
            .system
            .video_hacks()
            .used(top_core::HackId::X32FastCartridgeRom)
        {
            return Err(DebugError::IntegrityOption(
                "Fast cartridge ROM access requires a new load with the option off.",
            ));
        }
        if self.staging.view != S32xView::Composite {
            return Err(DebugError::IntegrityOption(
                "Split 32X video layer views are unavailable in integrity mode.",
            ));
        }
        if self.settings.enhanced_mix() {
            return Err(DebugError::IntegrityOption(
                "Audio enhancements must be off for an integrity claim.",
            ));
        }
        if !self.cheats.is_empty() {
            return Err(DebugError::IntegrityOption(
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
        self.clear_cheats_for_integrity();
        self.palette = None;
        self.staging.debugger.detach();
        self.staging.prefix = None;
        self.staging.layers = None;
        self.staging.view = S32xView::Composite;
        self.disable_rewind();
    }

    /// Enter or leave integrity mode, detaching probes, layers, cheats and
    /// rewind on entry. Delegates to [`Self::enter_integrity_claim`] on a
    /// clean cold boot; on a tainted or otherwise ineligible timeline, closes
    /// the mutation gate without minting an [`IntegrityClaim`].
    ///
    /// # Errors
    /// Refuses cooperative timing, live PRO boards or fast cartridge ROM hacks.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled && self.local_play_only() {
            return Err(crate::execution::ClaimRefusal::ExactRequired.into());
        }
        if enabled && self.has_accelerator() {
            return Err(DebugError::IntegrityOption(
                "Live PRO boards require Fastest with strict video off.",
            ));
        }
        if enabled
            && self
                .system
                .video_hacks()
                .used(top_core::HackId::X32FastCartridgeRom)
        {
            return Err(DebugError::IntegrityOption(
                "Fast cartridge ROM access requires a new load with the option off.",
            ));
        }
        if enabled {
            if self.integrity_gate.active_claim().is_some() {
                return Ok(());
            }
            if self
                .enter_integrity_claim(IntegrityClaim::Hardcore)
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

    fn apply_live_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        if self
            .settings
            .definition(key)
            .is_some_and(|option| !option.allowed_in_integrity_mode())
        {
            self.integrity_gate.check()?;
        }
        self.settings.update_live(key, value)?;
        if self.settings.is_audio_option(key) {
            self.system.set_audio_mix(self.settings.audio_mix());
            self.system.set_board_filter(self.settings.board_filter());
        }
        if key == APERTURE_KEY {
            self.crop_active = value == "active";
        }
        if key == DAC_PROFILE_KEY {
            let profile = self.settings.dac_profile();
            if self.profile.id != profile.id {
                self.set_dac_profile(profile);
            }
        }
        Ok(())
    }

    pub fn set_video_view(&mut self, view: S32xView) {
        if self.integrity_gate.forced && view != S32xView::Composite {
            return;
        }
        if self.staging.view != view {
            self.staging.view = view;
            if self.field_info.is_some() {
                self.render_s32x_view();
            }
        }
    }

    #[must_use]
    pub fn video_columns(&self) -> u8 {
        self.system.video_columns()
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        const PAL: NonZeroU64 = NonZeroU64::new(53_203_424 * 3).unwrap();
        const NTSC: NonZeroU64 = NonZeroU64::new(53_693_175 * 3).unwrap();
        if self.system.md_board().pal {
            PAL
        } else {
            NTSC
        }
    }

    #[must_use]
    pub fn pad_buttons(&self, port: PortId) -> Option<u16> {
        self.system.pad_buttons(port)
    }

    /// # Errors
    /// Returns the port or queue refusal for this sample.
    pub fn sample_pad(&mut self, port: u32, buttons_mask: u16) -> Result<(), EventError> {
        let port = md_port(port)?;
        let buttons = md_buttons(buttons_mask);
        if self.pad_buttons(port).is_none_or(|held| held == buttons) {
            return Ok(());
        }
        self.system
            .submit_input(self.system.cut(), port, InputEvent::Pad(buttons))
            .map_err(event_error)
    }

    #[must_use]
    pub fn active_video_lines(&self) -> u16 {
        self.system.video_active_area().1
    }
}

fn cooperative_report(epoch: u32) -> top_host_api::ExecutionReport {
    crate::execution::fast_report("32x-play", epoch, &[10, 50])
}

impl<const PEER: bool> CoreSession for NativeSession<top_core::S32xProfile<false, true, PEER>> {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(self.staging.execution.clone())
    }

    fn local_play_only(&self) -> bool {
        self.staging.execution != top_host_api::ExecutionReport::EXACT
    }

    fn lighter_execution(&self) -> Option<top_host_api::ExecutionAlternative> {
        if !PEER {
            return None;
        }
        Some(crate::execution::fast_alternative(
            cooperative_report(self.system.cooperative_epoch()?),
            &["execution-fast-note-s32x"],
        ))
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &self.caps
    }

    fn av_info(&self) -> AvInfo {
        let lines = if self.system.md_board().pal { 313 } else { 262 };
        let aspect = self.surface.aspect();
        AvInfo {
            width: self.surface.width() * u32::try_from(self.staging.view.panes()).unwrap(),
            height: self.surface.height(),
            max_width: 3 * u32::from(crate::system::LINE_TICKS / 6),
            max_height: u32::from(RASTER_ROWS) * 2,
            aspect: Ratio {
                numerator: aspect.numerator * self.staging.view.panes() as u64,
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
        None
    }
    fn memory(&self) -> &dyn MemoryMap {
        &NoMemory
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let cut = self.system.cut();
        let at = ev.at.filter(|at| *at != self.cut()).unwrap_or(cut);
        if at.domain != cut.domain || at.edge == u64::MAX {
            return Err(EventError::Unsupported);
        }
        if at.edge < cut.edge {
            return Err(EventError::Past);
        }
        match ev.kind {
            HostEventKind::Option { key, value }
                if key == crate::S32X_VIDEO_VIEW_KEY && at == cut =>
            {
                let view = S32xView::parse(&value).ok_or(EventError::Unsupported)?;
                if self.integrity_gate.forced && view != S32xView::Composite {
                    return Err(EventError::Refused);
                }
                self.set_video_view(view);
                Ok(())
            }
            HostEventKind::Pad { port, buttons } if at == cut => self.sample_pad(port, buttons),
            HostEventKind::Pad { port, buttons } => self
                .system
                .submit_input(at, md_port(port)?, InputEvent::Pad(md_buttons(buttons)))
                .map_err(event_error),
            kind if crate::md::is_port_input(&kind) => {
                let Some((port, event)) = crate::md::peripheral_input(&kind, self)? else {
                    return Ok(());
                };
                self.system
                    .submit_input(at, port, event)
                    .map_err(event_error)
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
                    .submit_input(
                        at,
                        md_port(port)?,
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
            HostEventKind::Reset(ResetKind::Soft) => {
                self.system.submit_soft_reset(at).map_err(event_error)?;
                self.staging.debugger.reset_dma(cut);
                if at == cut {
                    self.staging.debugger.chains.disturbed();
                }
                self.staging.debugger.clear_search();
                Ok(())
            }
            HostEventKind::Option { key, value }
                if at == cut && crate::settings::PAD_KEYS.contains(&key.as_str()) =>
            {
                crate::settings::apply_port_option(
                    self,
                    crate::settings::md_port_choice(&key, &value),
                )
            }
            HostEventKind::Option { key, value } if at == cut => {
                self.apply_live_option(&key, &value)
            }
            _ => Err(EventError::Unsupported),
        }
    }

    #[allow(clippy::too_many_lines)] // Capture and projection share the field writer borrows.
    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        if self.has_accelerator() && ctl.phase != top_host_api::ExecutionPhase::Retained {
            return RunOutcome::Stopped(stopped(self.cut(), self.cut()));
        }
        if self.staging.prefix.is_none() {
            self.apply_cheats_at_cut();
        }
        self.staging.native.info = None;
        self.capture.view = None;
        self.digests = None;
        self.field_info = None;
        let cut = self.cut();
        let prefix = self.staging.prefix.take();
        let Some(interval) = prefix
            .map(|(interval, _, _)| interval)
            .or_else(|| self.system.predict_field())
        else {
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        let target = Time::md(interval.end);
        let (mut video, pcm, projected) = self.capture.start(
            self.system.audio_position(),
            prefix.map(|(_, prefix, _)| prefix),
            None,
        );
        let layers = if ctl.video && self.staging.view != S32xView::Composite {
            Some(self.staging.layers.get_or_insert_with(Default::default))
        } else {
            self.staging.layers = None;
            None
        };
        let mut field_stop = None;
        let complete = if self.integrity_gate.check().is_ok() && self.staging.debugger.active() {
            let (outcome, complete) = crate::x32_video::debug_field(
                &mut self.system,
                ctl.phase,
                &mut self.staging.debugger,
                interval,
                self.next_index,
                &mut self.staging.recovery,
                &mut video,
                pcm,
                layers,
            );
            let cut = self.system.cut();
            let reason = match outcome {
                top_core::RunOutcome::Reached(at) if at == target => None,
                top_core::RunOutcome::Stopped { stops, .. } => {
                    Some(self.staging.debugger.stop(stopped(cut, target), stops))
                }
                top_core::RunOutcome::DeviceStopped { errors, stops, .. } => {
                    let reason = crate::md::device_stop(cut, target, errors);
                    Some(self.staging.debugger.stop(reason, stops))
                }
                _ => Some(stopped(cut, target)),
            };
            if let Some(mut reason) = reason {
                if cut != target {
                    self.staging.prefix = Some((
                        interval,
                        video.prefix(),
                        complete && prefix.is_none_or(|(_, _, c)| c),
                    ));
                    return RunOutcome::Stopped(reason);
                }
                // A stop tied with the field end publishes the retained field
                // now. The next command must start a fresh field.
                self.staging.debugger.finish_field(&mut reason);
                field_stop = Some(reason);
            }
            complete
        } else {
            macro_rules! field {
                ($exec:expr) => {
                    crate::x32_video::play_field(
                        &mut self.system,
                        $exec,
                        Some(interval),
                        self.next_index,
                        &mut self.staging.recovery,
                        &mut video,
                        pcm,
                        layers,
                    )
                };
            }
            let (outcome, complete) = if let Some(hooks) = self.staging.profiling {
                crate::system::profiled_play!(hooks, |exec| field!(exec))
            } else {
                #[cfg(feature = "x32-bench")]
                let result = {
                    #[cfg(feature = "x32-structural")]
                    let counters = self.staging.benchmark.counters.as_mut();
                    #[cfg(not(feature = "x32-structural"))]
                    let counters: Option<&mut top_core::Play> = None;
                    if let Some(exec) = counters {
                        field!(exec)
                    } else if let Some(hooks) = self.staging.benchmark.profile {
                        field!(&mut top_core::ProfiledPlay(hooks))
                    } else if self.staging.benchmark.exact {
                        field!(&mut top_core::Inspect::trace(
                            top_core::Silent,
                            top_core::TableKind::Exact
                        ))
                    } else {
                        field!(&mut top_core::Play)
                    }
                };
                #[cfg(not(feature = "x32-bench"))]
                let result = field!(&mut top_core::Play);
                result
            };
            match outcome {
                top_core::RunOutcome::Reached(at) if at == target => complete,
                top_core::RunOutcome::DeviceStopped { cut, errors, .. } => {
                    return RunOutcome::Stopped(crate::md::device_stop(cut, target, errors));
                }
                _ => return RunOutcome::Stopped(stopped(self.system.cut(), target)),
            }
        };
        if let Some(error) = self.system.live_m92_failure() {
            return live_m92_stop(self.system.cut(), target, self.next_index, error);
        }
        pcm.complete &= self.system.audio_position() == pcm.first + pcm.frames.len() as u64;
        let mut metadata = self.system.field_info(self.next_index, interval);
        metadata.complete &= complete && prefix.is_none_or(|(_, _, c)| c);
        let field = video.finish(metadata);
        self.next_index = self.next_index.wrapping_add(1);
        let mut info = project(&field, projected);
        info.complete &= pcm.complete;
        #[cfg(feature = "x32-bench")]
        let digest = !self.staging.benchmark.skip_digest;
        #[cfg(not(feature = "x32-bench"))]
        let digest = true;
        self.digests = digest
            .then(|| {
                field
                    .digest()
                    .zip(pcm.digest())
                    .map(|(vid2, aud1)| FrameDigests { vid2, aud1 })
            })
            .flatten();
        let view = (info, field.spans.len(), field.codes.len());
        if ctl.video {
            let (last, first) = self.system.video_field_rows(info.parity);
            self.surface.set_md_raster_order(last, first);
            self.surface
                .show_area(self.system.video_active_area(), self.crop_active);
            let field = Field {
                info,
                lines: projected,
                spans: field.spans,
                codes: field.codes,
                select: &[],
            };
            let info = self.field_info.insert(info);
            out.video = VideoOut::Software(
                self.staging.picture.render(
                    &mut self.surface,
                    self.profile,
                    &field,
                    self.staging
                        .layers
                        .as_ref()
                        .and_then(LayerTap::field)
                        .as_ref(),
                    self.staging.view,
                    info,
                    false,
                ),
            );
        }
        if ctl.audio && pcm.complete && !pcm.frames.is_empty() {
            out.audio.push(PcmBatch {
                first: pcm.first,
                rate: PCM_RATE,
                frames: &pcm.frames,
            });
        }
        if ctl.phase == top_host_api::ExecutionPhase::Retained {
            self.staging.saves.confirm(self.system.export_save());
        }
        self.capture.view = Some(view);
        field_stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        if ctx == StateContext::Netplay && self.local_play_only() {
            return Err(StateError::Refused);
        }
        self.save_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        if ctx == StateContext::Netplay && self.local_play_only() {
            return Err(StateError::Refused);
        }
        self.load_bytes(ctx, src)
    }
    fn release_state(&mut self, _: StateToken) {}
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let hacks = self.system.video_hacks();
        let mut report =
            self.settings
                .integrity(self.profile.id, hacks, false, self.integrity_gate.forced);
        if self.local_play_only()
            || self.outside_writes() != 0
            || hacks.used(top_core::HackId::X32FastCartridgeRom)
            || self.has_accelerator()
        {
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
    fn take_guest_diagnostics(&mut self) -> alloc::vec::Vec<top_host_api::guest::GuestDiagnostic> {
        self.system.take_guest_diagnostics()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.admit_s32x_debug().ok()?;
        Some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        if self.integrity_gate.forced {
            return None;
        }
        self.staging
            .layers
            .as_mut()
            .map(|tap| tap as &mut dyn LayerTap)
    }
}

fn layers_for_field<'a>(
    tap: Option<&'a crate::S32xLayers>,
    info: &top_host_api::FieldInfo,
) -> Option<Field<'a>> {
    tap.and_then(LayerTap::field).filter(|layer| {
        (layer.info.index, layer.info.start, layer.info.end) == (info.index, info.start, info.end)
    })
}

fn live_m92_stop(cut: Time, target: Time, field: u64, error: &str) -> RunOutcome {
    RunOutcome::Stopped(top_host_api::StopReason {
        device_errors: alloc::vec![top_host_api::DeviceFault {
            source: crate::M68K,
            code: 0,
            diagnostics: alloc::vec![top_host_api::Diagnostic::Media {
                frame: u32::try_from(field).unwrap_or(u32::MAX),
                container: "m92".into(),
                path: "Live Irem M92".into(),
                reason: error.into(),
            }],
        }],
        ..stopped(cut, target)
    })
}

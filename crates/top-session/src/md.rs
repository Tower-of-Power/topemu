// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::num::{NonZeroU16, NonZeroU64};
use top_core::{InputEvent, Md, PortId, RenderError, SubmitError, System, buttons};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, DebugError, DeviceFault, Diagnostic, EventError, Field,
    FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl,
    MemoryDescriptor, MemoryMap, OptionSet, PcmBatch, PortSet, Probe, Ratio, ResetKind, RunControl,
    RunOutcome, SessionCaps, SourceId, StateContext, StateError, StateSink, StateSource,
    StateToken, StopReason, Time, VideoOut,
};

use crate::{
    Capture, FrameDigests, IntegrityClaim, MdSettings, NativeSession, SessionSystem, Surface,
    VerifyGate, VerifyHold, project,
    settings::{APERTURE_KEY, DAC_PROFILE_KEY, PAD_KEYS, PbcLaunch},
    system::{LINE_TICKS, SAMPLE_RATE, stopped},
    verify::{check_fed, check_live, check_live_event, check_vacant, port_error},
};

/// The options that plug a controller in.
const PORT_OPTIONS: [&str; 3] = [PAD_KEYS[0], PAD_KEYS[1], PbcLaunch::PAD];

pub(crate) const RASTER_ROWS: u16 = 512;
pub(crate) const PCM_RATE: Ratio = Ratio {
    numerator: SAMPLE_RATE as u64,
    denominator: NonZeroU64::MIN,
};
/// The active picture of the nominal mode fills a 4:3 screen in both widths
/// and heights. The full raster keeps that pixel shape (ADR-0005 §3.2).
pub(crate) const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};

impl Surface {
    /// Full-aperture MD presentation with the power-on H32 grid.
    #[must_use]
    pub fn md() -> Self {
        let mut surface = Self::new(
            const { NonZeroU16::new(LINE_TICKS).unwrap() },
            const { NonZeroU16::new(RASTER_ROWS).unwrap() },
            ASPECT,
        );
        // Initial geometry is H32. The first captured field replaces it.
        // Fast H40 uses 3360 master clocks across 420 uniform dots (VDP
        // spec, Clocks). Other grids occupy the full 3420-clock aperture.
        surface.set_native_aperture(24, 3360 * 3);
        surface.start_grid(30);
        surface
    }
}

impl NativeSession<Md> {
    fn live_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        if PAD_KEYS.contains(&key) {
            if self.is_pbc() {
                return Err(EventError::Unsupported);
            }
            let (port, device) =
                crate::settings::md_port_choice(key, value).ok_or(EventError::Unsupported)?;
            return self
                .plug(port, device)
                .map_err(crate::settings::port_option_error);
        }
        if key == PbcLaunch::PAD && self.is_pbc() {
            return crate::settings::swap_converter_pad(self, value);
        }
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

    /// Select the diagnostic generic Global Exact driver and optional seeded
    /// field partitions. These controls are excluded from saved machine state.
    #[cfg(feature = "x32-bench")]
    pub fn benchmark_execution(&mut self, exact: bool, seed: Option<u64>) {
        self.staging.benchmark_exact = exact;
        self.staging.benchmark_seed = seed;
        self.staging.benchmark_cuts.clear();
    }
    /// Canonical hashes at the diagnostic partition cuts, including field ends.
    #[cfg(feature = "x32-bench")]
    #[must_use]
    pub fn benchmark_cuts(&self) -> &[(u64, u64)] {
        &self.staging.benchmark_cuts
    }

    /// Begin a fresh, feature-only P1 census at the next retained interval.
    #[cfg(feature = "x32-structural")]
    pub fn benchmark_census(&mut self) {
        self.staging.census = Some(top_core::structural::CountedPlay::default());
    }

    #[cfg(feature = "x32-structural")]
    #[must_use]
    pub fn benchmark_counters(&self) -> Option<core::cell::Ref<'_, top_core::structural::Totals>> {
        self.staging.census.as_ref().map(|c| c.0.borrow())
    }

    /// Explicit MD+ device status, including attachment and capability diagnostics.
    #[must_use]
    pub fn megasd_state(&self) -> Option<&top_core::cartridge::megasd::State> {
        self.system.megasd_state()
    }

    /// Whether this MD session has an XBAND composition.
    #[must_use]
    pub fn is_xband_pair(&self) -> bool {
        self.system.is_xband_pair()
    }

    /// Whether HACK-0022 supplies offline XBAND modem status.
    #[must_use]
    pub fn xband_offline(&self) -> bool {
        self.system.xband_offline()
    }

    /// Whether the cartridge carries the Tec Toy Mega Net modem UART.
    #[must_use]
    pub fn has_meganet(&self) -> bool {
        self.system
            .cartridge_board()
            .is_ok_and(|board| board.mapper == top_core::cartridge::Mapper::MegaNet)
    }

    /// Exchange bytes with a Mega Net modem UART between fields; see
    /// [`top_core::System::meganet_exchange`]. Received bytes change the
    /// machine from outside, so each exchange that delivers any is counted
    /// as an outside write. Refused while the integrity gate is closed.
    pub fn meganet_exchange(
        &mut self,
        rx: &[u8],
        carrier: bool,
        tx: &mut Vec<u8>,
    ) -> Option<usize> {
        if self.integrity_gate.forced {
            return None;
        }
        let taken = self.system.meganet_exchange(rx, carrier, tx)?;
        if taken != 0 {
            self.integrity_gate.record_outside_write();
        }
        Some(taken)
    }

    /// The surface policy is independent of machine execution and digests.
    pub fn set_dac_profile(&mut self, profile: crate::DacProfile) {
        self.profile = profile;
        self.staging.deferred.latest = None;
        self.surface.clear();
        self.field_info = None;
    }

    /// Current native horizontal mode, independent of the resolved pixel grid.
    #[must_use]
    pub fn video_columns(&self) -> u8 {
        self.system.video_columns()
    }

    /// Geometry of the current resolved picture for portable pointer hosts.
    #[must_use]
    pub fn gun_geometry(&self) -> top_host_api::GunGeometry {
        self.surface.gun_geometry(
            &self.system.video_active_area(),
            u16::from(self.system.video_columns()) * 8,
        )
    }

    /// Select instrumentation at the next Play interval. Never serialized.
    pub fn set_profiling(&mut self, hooks: Option<crate::profile::Callbacks>) {
        self.staging.profiling = hooks;
    }
    /// Takes ownership of a configured MD system with its default pad wiring.
    #[must_use]
    pub fn new(system: System<Md>) -> Self {
        let settings = MdSettings::from_system(&system);
        Self::configured(system, settings)
    }

    pub(crate) fn configured(mut system: System<Md>, mut settings: MdSettings) -> Self {
        settings.scope_svp(
            system
                .cartridge_board()
                .is_ok_and(|board| board.mapper == top_core::cartridge::Mapper::Svp),
        );
        settings.scope_xband(system.is_xband_pair());
        system.set_audio_mix(settings.audio_mix());
        system.set_board_filter(settings.board_filter());
        let mut surface = Surface::md();
        let (last, first) = system.video_field_rows(top_host_api::Parity::Progressive);
        surface.set_md_raster_order(last, first);
        let crop_active = settings.value(APERTURE_KEY) == Some("active");
        surface.show_area(system.video_active_area(), crop_active);
        let pbc = system.is_pbc();
        Self {
            staging: Box::new(system.staging(())),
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
                systems: vec!["md".into()],
                content_types: if pbc {
                    vec!["sms".into()]
                } else {
                    vec!["bin".into(), "md".into(), "gen".into(), "smd".into()]
                },
            },
            caps: SessionCaps {
                probe: true,
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            integrity_gate: crate::IntegrityGate::default(),
            next_index: 0,
            field_info: None,
            digests: None,
            cheats: top_cheats::Patches::new(),
            port_movie: None,
        }
    }

    /// Deliver sealed codes to the native presenter for subsequent video requests.
    pub fn defer_video(&mut self, spare: Option<Arc<crate::SealedField>>) {
        if !self.staging.deferred.enabled {
            self.staging.deferred.enabled = true;
            self.surface.release_pixels();
            self.field_info = None;
        }
        if self.staging.deferred.spare.is_none() {
            self.staging.deferred.spare =
                spare.filter(|p| Arc::strong_count(p) == 1 && Arc::weak_count(p) == 0);
        }
    }

    /// Number of fresh sealed packets allocated by this session.
    #[cfg(feature = "packet-allocation-count")]
    #[must_use]
    pub const fn packet_allocations(&self) -> usize {
        self.staging.deferred.allocations
    }

    /// The packet for the last run that produced native video.
    #[must_use]
    pub fn sealed_video(&self) -> Option<Arc<crate::SealedField>> {
        if self.staging.deferred.published {
            self.staging.deferred.latest.clone()
        } else {
            None
        }
    }

    /// Frequency of the reference ticks used by the session's cuts.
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

    /// Held buttons in MD layout on the pad attached to this port.
    #[must_use]
    pub fn pad_buttons(&self, port: PortId) -> Option<u16> {
        self.system.pad_buttons(port)
    }

    /// Sample a `RetroPad` at the current cut and queue a change if needed.
    ///
    /// # Errors
    /// Returns the port or queue refusal for this sample. A movie under Verify
    /// is the only input.
    pub fn sample_pad(&mut self, port: u32, buttons: u16) -> Result<(), EventError> {
        check_live(self.active_integrity_claim())?;
        self.queue_pad(self.cut(), port, buttons)
    }

    fn queue_pad(&mut self, at: Time, port: u32, mut buttons: u16) -> Result<(), EventError> {
        let port = md_port(port)?;
        let cut = self.cut();
        if self.is_pbc() {
            if port == PortId::One {
                self.queue_converter_pause(at, buttons & (1 << 2) != 0)?;
            }
            buttons &= !(1 << 2);
        }
        let buttons = md_buttons(buttons);
        if at == cut && self.pad_buttons(port).is_none_or(|held| held == buttons) {
            return Ok(());
        }
        self.system
            .submit_input(at, port, InputEvent::Pad(buttons))
            .map_err(event_error)
    }

    /// Submit the converter's independent Pause level at an MD cut.
    ///
    /// # Errors
    /// Refuses native MD, past or invalid cuts, a full host queue, and Verify.
    pub fn sample_converter_pause(&mut self, at: Time, pressed: bool) -> Result<(), EventError> {
        check_live(self.active_integrity_claim())?;
        self.queue_converter_pause(at, pressed)
    }

    fn queue_converter_pause(&mut self, at: Time, pressed: bool) -> Result<(), EventError> {
        self.system
            .submit_input(at, PortId::One, InputEvent::ConverterPause(pressed))
            .map_err(event_error)
    }

    /// Accuracy qualifier used by the converter's Mode 4 renderer.
    #[must_use]
    pub fn video_accuracy_label(&self) -> Option<&'static str> {
        self.system.video_accuracy_label()
    }

    #[must_use]
    pub const fn is_pbc(&self) -> bool {
        self.system.is_pbc()
    }

    #[must_use]
    pub fn pbc_uses_md_pad(&self) -> bool {
        self.is_pbc() && self.system.accessory(PortId::One) == top_core::Accessory::Pad3
    }

    #[must_use]
    pub fn is_pal(&self) -> bool {
        self.system.md_board().pal
    }

    /// Converter picture qualification and active compatibility policies.
    #[must_use]
    pub fn pbc_diagnostics(&self) -> Option<alloc::string::String> {
        self.video_accuracy_label().map(|accuracy| alloc::format!(
            "{accuracy}. Extended-height Mode 4 uses 192 rows (U-0500). Register commands retain CRAM write code 10 (U-0411)."
        ))
    }

    /// Base active picture height, independent of the selected aperture.
    #[must_use]
    pub fn active_video_lines(&self) -> u16 {
        self.system.video_active_area().1
    }

    /// Registry bitset (HACK-0001 in bit zero) for hacks reached during retained
    /// execution since starting or resetting this game. Savestate loads and
    /// rewinds leave this session history intact.
    #[must_use]
    pub const fn fired_video_hacks(&self) -> u32 {
        self.staging.fired_video_hacks
    }

    /// An active board profile, custom gain or stem mute changes the reference presentation.
    #[must_use]
    pub fn audio_enhanced(&self) -> bool {
        !self.integrity_gate.forced && self.settings.enhanced_mix()
    }

    /// The selected load-time settings can be used to configure the next load.
    #[must_use]
    pub fn settings(&self) -> &MdSettings {
        &self.settings
    }
}

impl NativeSession<Md> {
    /// An event from the player or from a movie, once its source is admitted.
    fn accept_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let cut = self.cut();
        let at = ev.at.unwrap_or(cut);
        if at.domain != cut.domain || at.edge == u64::MAX {
            return Err(EventError::Unsupported);
        }
        if at.edge < cut.edge {
            return Err(EventError::Past);
        }
        match ev.kind {
            HostEventKind::Pad { port, buttons } => self.queue_pad(at, port, buttons),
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
                self.staging.debug.clear_memory_search();
                if at == cut {
                    self.staging.debug.chains.disturbed();
                    self.clear_rewind();
                    self.note_reset(at);
                } else if self.observation_active() || self.staging.debug.has_conditional() {
                    // A private run may already have consumed old edges. The
                    // remaining entries and this accepted pulse fit in the
                    // core's host queue. Use its stable insertion order.
                    self.staging
                        .observation_resets
                        .retain(|queued| queued.edge >= cut.edge);
                    let position = self
                        .staging
                        .observation_resets
                        .partition_point(|queued| queued.edge <= at.edge);
                    self.staging.observation_resets.insert(position, at);
                }
                Ok(())
            }
            HostEventKind::Option { key, value } if at == cut => self.live_option(&key, &value),
            _ => Err(EventError::Unsupported),
        }
    }
}

impl VerifyGate for NativeSession<Md> {
    fn enter_verify(&mut self) -> Result<VerifyHold, DebugError> {
        check_vacant(self.active_integrity_claim())?;
        self.enter_integrity_claim(IntegrityClaim::Verify)?;
        Ok(VerifyHold::mint())
    }

    fn feed_verified(&mut self, _: &VerifyHold, event: HostEvent) -> Result<(), EventError> {
        check_fed(self.active_integrity_claim())?;
        match event.kind {
            HostEventKind::PortDevice { port, device } => {
                self.plug(port, device).map_err(port_error)
            }
            _ => self.accept_event(event),
        }
    }

    fn leave_verify(&mut self, _: VerifyHold) {
        self.leave_integrity_claim();
    }

    fn holds_verify(&self) -> bool {
        self.active_integrity_claim() == Some(IntegrityClaim::Verify)
    }
}

impl CoreSession for NativeSession<Md> {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &self.caps
    }

    fn av_info(&self) -> AvInfo {
        let lines = if self.system.md_board().pal { 313 } else { 262 };
        AvInfo {
            width: self.surface.width(),
            height: self.surface.height(),
            max_width: u32::from(LINE_TICKS / 6),
            max_height: u32::from(RASTER_ROWS) * 2,
            aspect: self.surface.aspect(),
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
        self
    }
    fn levels(&self) -> Option<&[Level]> {
        Some(self.system.levels())
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.system.take_guest_diagnostics()
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        check_live_event(self.active_integrity_claim(), &ev.kind, &PORT_OPTIONS)?;
        self.accept_event(ev)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.apply_cheats_at_cut();
        if let Some(run_ahead) = &mut self.staging.run_ahead {
            run_ahead.published = false;
        }
        self.staging.deferred.published = false;
        let allowed = self.integrity_gate.check().is_ok();
        if self.staging.debug.armed() && !allowed {
            out.video = VideoOut::None;
            self.capture.view = None;
            let cut = self.cut();
            let target = self
                .staging
                .partial
                .map_or_else(
                    || self.system.predict_field(),
                    |(interval, _)| Some(interval),
                )
                .map_or(cut, |interval| Time::md(interval.end));
            let mut reason = stopped(cut, target);
            reason.step_pending = self.staging.debug.step_pending();
            return RunOutcome::Stopped(reason);
        }
        let chunked = allowed && self.staging.debug.chunked();
        #[cfg(feature = "x32-bench")]
        let mut partition = self
            .staging
            .benchmark_seed
            .map(|seed| (seed ^ self.cut().edge, 2));
        let next_part = |at: Time, target: Time| {
            #[cfg(feature = "x32-bench")]
            if let Some((seed, left)) = &mut partition {
                if *left > 0 && target.edge - at.edge > 1 {
                    *seed ^= *seed << 13;
                    *seed ^= *seed >> 7;
                    *seed ^= *seed << 17;
                    *left -= 1;
                    return Time::md(at.edge + 1 + *seed % (target.edge - at.edge - 1));
                }
            }
            if chunked {
                Time::md(at.edge.saturating_add(896_040).min(target.edge))
            } else {
                target
            }
        };
        if !ctl.video || !self.staging.deferred.enabled {
            return self.run_frame_parts(ctl, out, next_part);
        }

        out.video = VideoOut::None;
        let result = self.run_frame_parts(
            RunControl {
                video: false,
                ..ctl
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: out.audio,
                effects: out.effects,
            },
            next_part,
        );
        if let Some(field) = self.capture.field() {
            let display = crate::sealed::MdDisplay {
                rows: self.system.video_field_rows(field.info.parity),
                active: self.crop_active.then(|| self.system.video_active_area()),
                aim: Some((
                    self.system.video_active_area(),
                    u16::from(self.system.video_columns()) * 8,
                )),
                profile: self.profile,
            };
            self.staging
                .deferred
                .seal(&field, display, &mut self.surface);
            if let Some(packet) = self.staging.deferred.latest.as_mut().and_then(Arc::get_mut) {
                packet.palette = self
                    .palette
                    .as_ref()
                    .and_then(|p| p.latest.as_ref())
                    .filter(|pixels| pixels.field == field.info)
                    .cloned();
            }
        }
        result
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.save_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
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
        let mut report = self.settings.integrity(
            self.profile.id,
            self.system
                .video_hacks()
                .with(top_core::HackId::XbandOffline, self.xband_offline()),
            self.using_svp_cartridge_boot(),
            self.integrity_gate.forced,
        );
        if self.outside_writes() != 0 {
            report
                .enhancements
                .push(top_host_api::EnhancementClass::MachineAltering);
        }
        report
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.integrity_gate.check().ok()?;
        Some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl NativeSession<Md> {
    fn run_frame_parts<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
        next_part: impl FnMut(Time, Time) -> Time,
    ) -> RunOutcome {
        // One dispatch per field: the Play instantiation (no journal) has
        // every observation publication const-folded away (schema \u00a78).
        let allowed = self.integrity_gate.check().is_ok();
        if self.observation_active() {
            self.run_frame_checked_parts::<true>(ctl, out, allowed, next_part)
        } else {
            self.run_frame_checked_parts::<false>(ctl, out, allowed, next_part)
        }
    }

    #[allow(clippy::too_many_lines)] // Keep the field completion path and its output borrows together.
    pub(crate) fn run_frame_checked_parts<'frame, const PUBLISH: bool>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
        allowed: bool,
        next_part: impl FnMut(Time, Time) -> Time,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        self.capture.view = None;
        self.digests = None;
        self.field_info = None;
        let cut = self.cut();
        let partial = self.staging.partial.take();
        if self.system.is_pbc() {
            if ctl.phase != top_host_api::ExecutionPhase::Retained || partial.is_none() {
                self.staging.pbc_save_start.clear();
            }
            if ctl.phase == top_host_api::ExecutionPhase::Retained
                && partial.is_none()
                && let Some(save) = self.system.pbc_battery_save()
            {
                self.staging.pbc_save_start.extend_from_slice(save.bytes);
            }
        }
        if partial.is_none()
            && !self.integrity_gate.forced
            && ctl.phase == top_host_api::ExecutionPhase::Retained
            && self
                .staging
                .debug
                .apply_boundary_locks(&mut self.system, true)
        {
            self.integrity_gate.record_outside_write();
        }
        let Some(interval) = partial
            .map(|(interval, _)| interval)
            .or_else(|| self.system.predict_field())
        else {
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        let target = Time::md(interval.end);
        let armed = allowed
            && ctl.phase == top_host_api::ExecutionPhase::Retained
            && self.staging.debug.armed();
        let (mut video, pcm, projected) = self.capture.start(
            self.system.audio_position(),
            partial.map(|(_, prefix)| prefix),
            self.palette.as_mut().map(|palette| &mut palette.codes),
        );
        let prior_hacks = self.staging.fired_video_hacks;
        let mut stop = self
            .staging
            .run_chunks::<PUBLISH>(
                &mut self.system,
                target,
                (allowed, ctl.phase == top_host_api::ExecutionPhase::Retained),
                &mut video,
                pcm,
                next_part,
            )
            .err();
        if ctl.phase != top_host_api::ExecutionPhase::Retained {
            self.staging.fired_video_hacks = prior_hacks;
        }
        if let Some(reason) = stop.as_mut() {
            reason.field_target = target;
            reason.step_pending = self.staging.debug.step_pending();
            if reason.cut != target {
                self.staging.partial = Some((interval, video.prefix()));
                let field = video.finish(self.system.field_info(self.next_index, interval));
                let mut info = project(&field, projected);
                info.end = reason.cut;
                info.complete = false;
                self.capture.view = Some((info, field.spans.len(), field.codes.len()));
                if PUBLISH && ctl.phase == top_host_api::ExecutionPhase::Retained {
                    if let Some(journal) = &mut self.staging.observation {
                        journal.on_retained_return(reason.cut, true);
                    }
                }
                return RunOutcome::Stopped(stop.unwrap());
            }
        }
        if armed {
            let requested = stop.is_some();
            let mut reason = stop.take().unwrap_or_else(|| stopped(target, target));
            self.staging
                .debug
                .finish_field(self.next_index, &mut reason);
            if requested || !reason.stops.is_empty() || !reason.device_errors.is_empty() {
                stop = Some(reason);
            }
        }
        if let Some(reason) = &mut stop {
            reason.field_finalized = true;
        }
        pcm.complete &= self.system.audio_position() == pcm.first + pcm.frames.len() as u64;
        let mut metadata = self.system.field_info(self.next_index, interval);
        metadata.complete &= !core::mem::take(&mut self.staging.missing_prefix);
        let field = video.finish(metadata);
        let field_id = self.next_index;
        self.next_index = field_id.wrapping_add(1);
        if !self.integrity_gate.forced
            && ctl.phase == top_host_api::ExecutionPhase::Retained
            && self
                .staging
                .debug
                .apply_boundary_locks(&mut self.system, false)
        {
            self.integrity_gate.record_outside_write();
        }
        let mut info = project(&field, projected);
        info.complete &= pcm.complete;
        self.digests = field
            .digest()
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        let view = (info, field.spans.len(), field.codes.len());
        if let Some(palette) = &mut self.palette {
            palette.complete(
                &Field {
                    info,
                    lines: projected,
                    spans: field.spans,
                    codes: field.codes,
                    select: &[],
                },
                self.system.video_field_rows(info.parity),
                self.crop_active.then(|| self.system.video_active_area()),
            );
        }

        if ctl.video {
            let (last, first) = self.system.video_field_rows(info.parity);
            self.surface.set_md_raster_order(last, first);
            self.surface.resolve(
                &Field {
                    info,
                    lines: projected,
                    spans: field.spans,
                    codes: field.codes,
                    select: &[],
                },
                self.profile,
            );
            self.surface
                .show_area(self.system.video_active_area(), self.crop_active);
            let info = self.field_info.insert(info);
            out.video = VideoOut::Software(self.surface.frame(info));
        }
        if ctl.audio && pcm.complete && !pcm.frames.is_empty() {
            out.audio.push(PcmBatch {
                first: pcm.first,
                rate: PCM_RATE,
                frames: &pcm.frames,
            });
        }
        if ctl.phase == top_host_api::ExecutionPhase::Retained {
            self.staging.debug.finish_vdp_raster_field(field.info);
            self.staging.confirm_xband_game_save(&self.system);
            if let Ok(bytes) = self.system.export_save()
                && (!self.system.is_pbc()
                    || (bytes.len() == self.staging.pbc_save_start.len()
                        && bytes != self.staging.pbc_save_start))
            {
                self.staging.saves.confirm(bytes);
            }
            if PUBLISH {
                if let Some(journal) = &mut self.staging.observation {
                    journal.on_retained_return(target, false);
                }
            }
        }
        self.capture.view = Some(view);
        stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }
}

pub(crate) const fn event_error(error: SubmitError) -> EventError {
    match error {
        SubmitError::Past => EventError::Past,
        SubmitError::Full => EventError::Full,
        SubmitError::Invalid => EventError::Unsupported,
    }
}

pub(crate) const fn md_port(port: u32) -> Result<PortId, EventError> {
    match port {
        0 => Ok(PortId::One),
        1 => Ok(PortId::Two),
        _ => Err(EventError::Unsupported),
    }
}

pub(crate) const fn md_buttons(mask: u16) -> u16 {
    // RETRO_DEVICE_ID_JOYPAD_{B,Y,SELECT,START,UP,DOWN,LEFT,RIGHT,A,X,L,R}.
    // Frontend plan 3.1: RetroPad Y, B, A are A, B, C; L, X, R are X, Y,
    // Z; Select is Mode. The positions match, not the letters.
    const MAP: [u16; 12] = [
        buttons::B,
        buttons::A,
        buttons::MODE,
        buttons::START,
        buttons::UP,
        buttons::DOWN,
        buttons::LEFT,
        buttons::RIGHT,
        buttons::C,
        buttons::Y,
        buttons::X,
        buttons::Z,
    ];
    let mut result = 0;
    let mut i = 0;
    while i < MAP.len() {
        if mask & (1 << i) != 0 {
            result |= MAP[i];
        }
        i += 1;
    }
    result
}

pub(crate) fn device_stop(
    cut: Time,
    target: Time,
    errors: Vec<(top_core::SourceId, RenderError)>,
) -> StopReason {
    StopReason {
        device_errors: errors
            .into_iter()
            .map(|(_, error)| {
                let (code, diagnostics) = match error {
                    RenderError::UnknownClock => (0, Vec::new()),
                    RenderError::DisabledHacks(hacks) => {
                        (1, vec![Diagnostic::Value(u64::from(hacks.bits()))])
                    }
                    RenderError::DmaCopyCd4Clear => (2, Vec::new()),
                    RenderError::Slot => (3, Vec::new()),
                    RenderError::PbcTransferBusy => (7, vec![Diagnostic::Evidence("U-0503")]),
                    RenderError::CpuClockMultiplier => (8, Vec::new()),
                    RenderError::LegacySchedule => (4, Vec::new()),
                    RenderError::UnsupportedPlaneSize => (5, vec![Diagnostic::Evidence("U-0105")]),
                    RenderError::DebugMode => (6, vec![Diagnostic::Evidence("U-0003")]),
                    RenderError::DebugWrite {
                        selector,
                        word,
                        master: _,
                        pc,
                        required,
                    } => {
                        let mut details = vec![
                            Diagnostic::Evidence("U-0003"),
                            Diagnostic::Value(u64::from(selector)),
                            Diagnostic::Value(u64::from(word)),
                        ];
                        if let Some(pc) = pc {
                            details.push(Diagnostic::Address(u64::from(pc)));
                        }
                        if required.bits() == 0 {
                            (6, details)
                        } else {
                            details.insert(0, Diagnostic::Value(u64::from(required.bits())));
                            (1, details)
                        }
                    }
                    RenderError::PsgOverride(word) => (
                        6,
                        vec![
                            Diagnostic::Evidence("U-0003"),
                            Diagnostic::Value(u64::from(word)),
                        ],
                    ),
                };
                DeviceFault {
                    source: SourceId(0),
                    code,
                    diagnostics,
                }
            })
            .collect(),
        ..stopped(cut, target)
    }
}

pub(crate) struct NoMemory;
impl MemoryMap for NoMemory {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }
    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

#[cfg(test)]
#[path = "../tests/support/md.rs"]
mod tests;

pub(crate) const fn is_port_input(kind: &HostEventKind) -> bool {
    matches!(
        kind,
        HostEventKind::Ps2Byte { .. }
            | HostEventKind::TenKey { .. }
            | HostEventKind::Activator { .. }
            | HostEventKind::TapPad { .. }
            | HostEventKind::Mouse { .. }
            | HostEventKind::SaturnKey { .. }
            | HostEventKind::XbandKey { .. }
            | HostEventKind::SaturnLeds { .. }
    )
}

/// Validate the host port and translate only the attachment's supported events.
pub(crate) fn peripheral_input(
    kind: &HostEventKind,
    ports: &impl PortSet,
) -> Result<Option<(PortId, InputEvent)>, EventError> {
    use crate::{
        MD_ACTIVATOR, MD_EA_TAP, MD_MEGA_MOUSE, MD_PS2_HIGH, MD_PS2_LOW, MD_SATURN_KEYBOARD,
        MD_SEGA_MOUSE, MD_TEAM_PLAYER, MD_TEN_KEY, MD_XBAND_KEYBOARD,
    };
    let (port, event, accepted) = match *kind {
        HostEventKind::Ps2Byte { port, byte } => (
            port,
            InputEvent::Ps2Byte(byte),
            matches!(ports.device(port), Some(MD_PS2_LOW | MD_PS2_HIGH)),
        ),
        HostEventKind::TenKey { port, rows } => (
            port,
            InputEvent::TenKey(rows),
            ports.device(port) == Some(MD_TEN_KEY),
        ),
        HostEventKind::Activator { port, sensors } => (
            port,
            InputEvent::Activator(sensors),
            ports.device(port) == Some(MD_ACTIVATOR),
        ),
        HostEventKind::TapPad {
            port,
            socket,
            buttons,
            ea,
        } => {
            if socket >= 4 {
                return Err(EventError::Unsupported);
            }
            let pressed = md_buttons(buttons);
            if ea {
                (
                    port,
                    InputEvent::EaPad { socket, pressed },
                    ports.device(port) == Some(MD_EA_TAP),
                )
            } else {
                (
                    port,
                    InputEvent::TapPad { socket, pressed },
                    ports.device(port) == Some(MD_TEAM_PLAYER),
                )
            }
        }
        HostEventKind::Mouse {
            port,
            dx,
            dy,
            buttons,
        } => (
            port,
            InputEvent::Mouse {
                socket: 0,
                dx,
                dy,
                buttons,
            },
            matches!(ports.device(port), Some(MD_SEGA_MOUSE | MD_MEGA_MOUSE)),
        ),
        HostEventKind::XbandKey { port, scan } => (
            port,
            InputEvent::XbandKey(scan),
            ports.device(port) == Some(MD_XBAND_KEYBOARD),
        ),
        HostEventKind::SaturnKey { port, code, down } => (
            port,
            InputEvent::SaturnKey { code, down },
            ports.device(port) == Some(MD_SATURN_KEYBOARD),
        ),
        HostEventKind::SaturnLeds { port, locks } => (
            port,
            InputEvent::SaturnLeds(locks & 7),
            ports.device(port) == Some(MD_SATURN_KEYBOARD),
        ),
        _ => return Err(EventError::Unsupported),
    };
    Ok(accepted.then_some((md_port(port)?, event)))
}

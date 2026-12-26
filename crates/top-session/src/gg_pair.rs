// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    System,
    av::{self, FieldPrefix},
    sms::{
        FIELD_TICKS, GgPair, GgPairExt, GgPairSessionIdentity, GgPairStateExt, GgSeat, SmsInput,
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DebugError, EnhancementClass, EventError,
    ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionDef, OptionSet, OptionValue, PcmBatch,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, Time, VideoOut,
};

use crate::{
    Capture, HostedRewindPicture, IntegrityClaim, IntegrityGate,
    hosted_rewind::StoredPicture,
    md::event_error,
    persistence::PairSaves,
    sms::{PCM_RATE, pad_bits},
    state::PairStates,
    system::{PairOutput, pair_interval, stopped},
    video::{GgComposite, PAIR_ASPECT, PAIR_HEIGHT, PAIR_WIDTH},
};

pub const GG_AUDIO_FOCUS_KEY: &str = "gg_link_audio_focus";

/// Ordered, pre-mix digests of one seat. The LCD has no new picture in
/// the unstable NTSC 240-line selection, where the composite holds that half.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GgSeatDigests {
    pub vid2: Option<u64>,
    pub aud1: u64,
}

/// One native session for two linked Game Gears, on a common cut.
pub struct GgPairSession {
    pub(crate) system: Box<System<GgPair>>,
    pub(crate) states: Box<PairStates>,
    pub(crate) saves: PairSaves,
    pub(crate) presentation: PairPresentation,
    pub(crate) prediction: Option<Box<crate::run_ahead::PairPrediction>>,
    pub(crate) gate: IntegrityGate,
    output: Box<PairOutput>,
    focus: GgSeat,
    schema: Vec<OptionDef>,
    devices: [PortDevice; 1],
    info: CoreInfo,
    caps: SessionCaps,
}

pub(crate) struct PairPresentation {
    captures: [Capture; 2],
    composite: GgComposite,
    prefix: Option<(bool, [FieldPrefix; 2])>,
    opening: [Option<(u16, u16, u64)>; 2],
    digests: Option<[GgSeatDigests; 2]>,
    pub(crate) confirmable_cut: Option<Time>,
    pub(crate) info: Option<top_host_api::FieldInfo>,
}

impl PairPresentation {
    pub(crate) fn new() -> Self {
        use top_core::sms::{LINES_PER_FIELD, SOURCE_WIDTH};
        let lines = usize::from(LINES_PER_FIELD);
        Self {
            captures: core::array::from_fn(|_| {
                Capture::with_capacity(lines, lines, lines * usize::from(SOURCE_WIDTH))
            }),
            composite: GgComposite::new(),
            prefix: None,
            opening: [None; 2],
            digests: None,
            confirmable_cut: None,
            info: None,
        }
    }

    pub(crate) fn discard(&mut self) {
        self.prefix = None;
        self.digests = None;
        self.info = None;
        self.confirmable_cut = None;
        self.composite.clear();
    }

    pub(crate) fn frame(&self) -> VideoOut<'_> {
        self.info.as_ref().map_or(VideoOut::None, |info| {
            VideoOut::Software(self.composite.frame(info))
        })
    }

    /// Both screens for the rewind history. `None` without a picture.
    pub(crate) fn store(&self) -> Option<StoredPicture<top_host_api::FieldInfo>> {
        let info = self.info?;
        let frame = self.composite.frame(&info);
        let pixels = HostedRewindPicture {
            width: frame.width,
            height: frame.height,
            pitch: frame.pitch,
            format: frame.format,
            aspect: frame.aspect,
            pixels: frame.pixels.into(),
        };
        Some(StoredPicture::new(Arc::new(pixels), info))
    }

    /// Show the screens of a rewind cut. A damaged picture loses only itself:
    /// the machine state is intact.
    pub(crate) fn restore(&mut self, stored: &StoredPicture<top_host_api::FieldInfo>) {
        if let Ok(picture) = stored.pixels() {
            self.composite.show(&picture.pixels);
            self.info = Some(stored.about);
        }
    }

    pub(crate) const fn stopped_mid_field(&self) -> bool {
        self.prefix.is_some()
    }

    pub(crate) fn copy_picture_from(&mut self, other: &Self) {
        self.composite.copy_picture_from(&other.composite);
    }
}

impl GgPairSession {
    /// Wrap a pair whose initial battery images have already been resolved.
    #[must_use]
    pub fn from_gg_pair_system(system: System<GgPair>) -> Self {
        Self::with_pair_system(system, false)
    }

    pub(crate) fn with_pair_system(system: System<GgPair>, create_b: bool) -> Self {
        let saves = PairSaves::new(&system, create_b);
        Self {
            states: Box::new(PairStates::new(&system)),
            output: Box::new(PairOutput::new(&system)),
            system: Box::new(system),
            saves,
            presentation: PairPresentation::new(),
            prediction: None,
            gate: IntegrityGate::default(),
            focus: GgSeat::A,
            schema: vec![OptionDef {
                key: GG_AUDIO_FOCUS_KEY.into(),
                label: "Audio focus".into(),
                description: "Choose the Game Gear heard through the stereo output.".into(),
                category: None,
                values: [("a", "Game Gear A"), ("b", "Game Gear B")]
                    .map(|(key, label)| OptionValue {
                        key: key.into(),
                        label: label.into(),
                    })
                    .into(),
                default: "a".into(),
                takes_effect_on_load: false,
                enhancement: Some(EnhancementClass::FinalPresentation),
            }],
            devices: [PortDevice {
                id: 1,
                label: "Game Gear pad".into(),
            }],
            info: CoreInfo {
                name: "TopEmu".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["gg".into()],
                content_types: vec!["gg".into()],
            },
            caps: SessionCaps {
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: System::<GgPair>::PRESERVES_STATE_ON_LOAD_FAILURE,
                ..SessionCaps::default()
            },
        }
    }

    #[must_use]
    pub const fn ticks_per_second(&self) -> NonZeroU64 {
        const { NonZeroU64::new(top_core::sms::TICK_RATE).unwrap() }
    }

    #[must_use]
    pub fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub fn session_identity(&self) -> GgPairSessionIdentity {
        self.system.gg_pair_session_identity()
    }

    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.system.gg_pair_content_hash()
    }

    #[must_use]
    pub const fn digests(&self) -> Option<[GgSeatDigests; 2]> {
        self.presentation.digests
    }

    #[must_use]
    pub fn sms_input_slots_remaining(&self, seat: GgSeat) -> usize {
        self.system.sms_input_slots_remaining(seat)
    }

    #[must_use]
    pub const fn audio_focus(&self) -> GgSeat {
        self.focus
    }

    pub const fn set_audio_focus(&mut self, seat: GgSeat) {
        self.focus = seat;
    }

    /// The active ADR-0005 integrity claim, if one is currently held.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.gate.active_claim()
    }

    /// Whether the pair's integrity gate is currently closed.
    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.gate.forced
    }

    /// External writes recorded since power-on.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.gate.outside_writes
    }

    /// Admit the common cold-boot epoch after checking both seats.
    ///
    /// # Errors
    /// Refuses machine-altering options on either seat or invalidated provenance.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        IntegrityGate::check_enhanced_psg(
            self.session_identity()
                .manifest
                .seats
                .iter()
                .any(|seat| seat.enhanced_psg.is_some()),
        )?;
        self.gate.check_entry(self.cut().edge)?;
        crate::execution::check_session(self, claim)?;
        self.gate.enter(claim);
        self.prediction = None;
        self.clear_rewind();
        self.states.rewind = None;
        Ok(())
    }

    /// End the active integrity claim immediately. Re-entering requires a
    /// fresh cold boot so no claim spans a gap.
    pub const fn leave_integrity_claim(&mut self) {
        self.gate.leave();
    }

    /// Delegate to [`Self::enter_integrity_claim`] with
    /// [`IntegrityClaim::Hardcore`] or [`Self::leave_integrity_claim`].
    ///
    /// # Errors
    /// Same as [`Self::enter_integrity_claim`].
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.gate.active_claim().is_some() {
                return Ok(());
            }
            self.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    pub(crate) fn advance_field(
        &mut self,
        ctl: RunControl,
        audio: &mut dyn top_host_api::AudioSink,
    ) -> RunOutcome {
        let presentation = &mut self.presentation;
        presentation.digests = None;
        presentation.info = None;
        presentation.confirmable_cut = None;
        let cut = self.system.cut();
        let Some(mut info) = pair_interval(cut, self.system.gg_field_origin()) else {
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        let prefix = presentation.prefix.take();
        if let Some((complete, _)) = prefix {
            info.complete = complete;
        } else {
            presentation.opening = [None; 2];
        }
        let [a, b] = &mut presentation.captures;
        // The native boards share the clock and PCM rate. Both always advance
        // their mixers, so switching focus keeps one continuous sample index.
        let [first_a, first_b] = self.system.gg_audio_positions();
        debug_assert_eq!(first_a, first_b);
        let (mut video_a, pcm_a, _) = a.start(first_a, prefix.map(|(_, p)| p[0]), None);
        let (mut video_b, pcm_b, _) = b.start(first_b, prefix.map(|(_, p)| p[1]), None);
        let target = Time::md(info.end);
        let result = self.output.play(
            &mut self.system,
            target,
            [&mut video_a, &mut video_b],
            [pcm_a, pcm_b],
        );
        for (opening, first) in presentation.opening.iter_mut().zip(self.output.openings()) {
            *opening = opening.or(first);
        }
        if let Err(stop) = result {
            // Remember whether there was a prefix at the time of an external load.
            presentation.prefix = Some((info.complete, [video_a.prefix(), video_b.prefix()]));
            return RunOutcome::Stopped(stop);
        }

        let mut pcm = [pcm_a, pcm_b];
        let positions = self.system.gg_audio_positions();
        debug_assert_eq!(positions[0], positions[1]);
        for (capture, position) in pcm.iter_mut().zip(positions) {
            capture.complete &= position == capture.first + capture.frames.len() as u64;
        }
        let mut field_info = info;
        let mut digests = [None; 2];
        for (seat, mut field) in GgSeat::ALL
            .into_iter()
            .zip([video_a.finish(info), video_b.finish(info)])
        {
            let i = seat as usize;
            field.source = av::SourceId::GameGear;
            let aperture = self.system.gg_lcd_aperture(seat);
            let vid2 =
                presentation
                    .composite
                    .resolve(seat, &field, aperture, presentation.opening[i]);
            field_info.complete &=
                field.info.complete && pcm[i].complete && (aperture.is_none() || vid2.is_some());
            digests[i] = pcm[i].digest().map(|aud1| GgSeatDigests { vid2, aud1 });
        }
        let selected = &pcm[self.focus as usize];
        if ctl.audio && selected.complete && !selected.frames.is_empty() {
            audio.push(PcmBatch {
                first: selected.first,
                rate: PCM_RATE,
                frames: &selected.frames,
            });
        }
        presentation.info = Some(crate::project_info(field_info));
        if field_info.complete {
            presentation.digests = digests[0].zip(digests[1]).map(|(a, b)| [a, b]);
        }
        if ctl.phase != ExecutionPhase::Speculative {
            presentation.confirmable_cut = Some(target);
        }
        if ctl.phase == ExecutionPhase::Retained {
            let _ = self.confirm_battery();
        }
        RunOutcome::FrameDone
    }
}

impl CoreSession for GgPairSession {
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
        AvInfo {
            width: u32::from(PAIR_WIDTH),
            height: u32::from(PAIR_HEIGHT),
            max_width: u32::from(PAIR_WIDTH),
            max_height: u32::from(PAIR_HEIGHT),
            aspect: PAIR_ASPECT,
            fps: Ratio {
                numerator: top_core::sms::TICK_RATE / 45,
                denominator: NonZeroU64::new(FIELD_TICKS / 45).unwrap(),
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
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let at = ev.at.unwrap_or_else(|| self.cut());
        if at.domain != self.cut().domain {
            return Err(EventError::Unsupported);
        }
        if at.edge < self.cut().edge {
            return Err(EventError::Past);
        }
        match ev.kind {
            HostEventKind::Pad { port, buttons } => {
                let seat = GgSeat::ALL
                    .get(port as usize)
                    .copied()
                    .ok_or(EventError::Unsupported)?;
                self.system
                    .gg_submit_input(
                        seat,
                        at,
                        SmsInput::PadAWithConsole {
                            held: pad_bits(buttons),
                            pressed: buttons & (1 << 3) != 0,
                        },
                    )
                    .map_err(event_error)
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                self.system.gg_submit_reset(at).map_err(event_error)?;
                self.discard_pair_output();
                Ok(())
            }
            HostEventKind::Option { key, value }
                if at == self.cut() && key == GG_AUDIO_FOCUS_KEY =>
            {
                self.focus = match value.as_str() {
                    "a" => GgSeat::A,
                    "b" => GgSeat::B,
                    _ => return Err(EventError::Unsupported),
                };
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let result = self.advance_field(ctl, out.audio);
        out.video = if ctl.video {
            self.presentation.frame()
        } else {
            VideoOut::None
        };
        result
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.save_pair_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.load_pair_bytes(ctx, src)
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
        if self.system.gg_link_options().cable_model {
            report.hacks.push("HACK-0015".into());
        }
        if self
            .session_identity()
            .manifest
            .seats
            .iter()
            .any(|seat| seat.enhanced_psg.is_some())
        {
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        report
    }
}

impl PortSet for GgPairSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(1)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl OptionSet for GgPairSession {
    fn categories(&self) -> &[top_host_api::OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.schema
    }

    fn value(&self, key: &str) -> Option<&str> {
        (key == GG_AUDIO_FOCUS_KEY).then_some(match self.focus {
            GgSeat::A => "a",
            GgSeat::B => "b",
        })
    }
}

impl MemoryMap for GgPairSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }
    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

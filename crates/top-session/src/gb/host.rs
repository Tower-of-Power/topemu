// SPDX-License-Identifier: MPL-2.0
use alloc::{format, vec, vec::Vec};
use core::fmt::Write as _;
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, EnhancementClass, EventError,
    ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, OptionValue,
    PortDevice, PortSet, Probe, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext,
    StateError, StateSink, StateSource, StateToken, StopReason, VideoOut,
};

use super::{
    GbLcdCorrection, GbMovieEntry, GbPalette, GbSession, state,
    video::{HEIGHT, PCM_RATE, WIDTH, ratio},
};

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

const PALETTE: &str = "gb.palette";
const CORRECTION: &str = "gb.lcd.correction";
const BLEND: &str = "gb.lcd.blend";
const RUN_AHEAD: &str = "gb.run_ahead";

impl CoreSession for GbSession {
    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &CAPS
    }

    fn av_info(&self) -> AvInfo {
        let (width, height) = self.presentation.bounds().unwrap_or((WIDTH, HEIGHT));
        AvInfo {
            width: u32::try_from(width).unwrap_or_default(),
            height: u32::try_from(height).unwrap_or_default(),
            max_width: 160,
            max_height: 144,
            aspect: ratio(width as u64, height as u64),
            fps: ratio(262_144, 4_389),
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
        Some(&self.levels)
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        let accepted_at = self.cut();
        let at = event.at.unwrap_or(accepted_at);
        if let HostEventKind::Option { key, value } = &event.kind {
            if at != accepted_at {
                return Err(EventError::Unsupported);
            }
            return self.set_option(key, value);
        }
        if matches!(event.kind, HostEventKind::GbCameraFrame { .. })
            && self.movie.is_none()
            && self.system.gb_cart().config().mapper != top_core::gb::MapperKind::Camera
        {
            return Err(EventError::Unsupported);
        }
        self.dispatch(at, &event.kind)?;
        if let Some(movie) = &mut self.movie {
            movie.entries.push(GbMovieEntry {
                accepted_at,
                at,
                kind: event.kind,
            });
        }
        Ok(())
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let target = state::horizon(self.cut());
        if !matches!(self.advance(target, ctl.phase, ctl.video), Ok(Some(_))) {
            return RunOutcome::Stopped(StopReason {
                cut: self.cut(),
                stops: Vec::new(),
                device_errors: Vec::new(),
                step_pending: false,
                field_target: target,
                field_finalized: false,
            });
        }
        if ctl.audio && ctl.phase != ExecutionPhase::Speculative {
            self.deliver_audio(out.audio);
        }
        self.debug.apu.frame_done();
        self.capture.reset(self.system.gb_video_start());
        if ctl.video {
            self.present_frame(ctl.phase);
            out.video = self
                .retained_picture()
                .map_or(VideoOut::None, VideoOut::Software);
        } else {
            self.display.invalidate();
        }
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

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let (role, firmware, hash) = self.system.gb_firmware();
        let mut sha1 = alloc::string::String::new();
        for byte in hash {
            let _ = write!(sha1, "{byte:02x}");
        }
        let profile = self.system.gb_profile();
        let mut options = vec![
            ("gb.profile".into(), format!("{profile:?}")),
            ("gb.firmware_role".into(), role.id().into()),
            ("gb.firmware_class".into(), format!("{firmware:?}")),
            ("gb.firmware_sha1".into(), sha1),
            ("gb.rtc_epoch".into(), format!("{}", self.rtc.anchor())),
        ];
        options.extend(
            [PALETTE, CORRECTION, BLEND, RUN_AHEAD]
                .into_iter()
                .filter_map(|key| self.value(key).map(|value| (key.into(), value.into()))),
        );
        let mut enhancements = Vec::new();
        if self.presentation != super::GbPresentation::default() {
            enhancements.push(EnhancementClass::FinalPresentation);
        }
        if !self.cheats.is_empty() || self.run_ahead.is_some() || !firmware.claim_eligible() {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        IntegrityReport {
            options,
            hacks: Vec::new(),
            enhancements,
        }
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.debug.take_faults()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.apu_debug_allowed().then_some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl GbSession {
    fn set_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        let mut settings = self.presentation;
        match (key, value) {
            (PALETTE, "green") => settings.palette = GbPalette::Green,
            (PALETTE, "pocket") => settings.palette = GbPalette::PocketGrey,
            (CORRECTION, "off") => settings.correction = GbLcdCorrection::Off,
            (CORRECTION, "cgb") => settings.correction = GbLcdCorrection::Cgb,
            (CORRECTION, "agb") => settings.correction = GbLcdCorrection::Agb,
            (BLEND, "off") => settings.blend = 0,
            (BLEND, "half") => settings.blend = 128,
            (RUN_AHEAD, "0" | "1" | "2") => {
                return self.set_run_ahead(value.as_bytes()[0] - b'0');
            }
            _ => return Err(EventError::Unsupported),
        }
        self.set_presentation(settings)
    }

    fn present_frame(&mut self, phase: ExecutionPhase) {
        let predicted = phase == ExecutionPhase::Retained
            && self
                .run_ahead
                .is_some_and(|depth| self.predict(depth).unwrap_or(false));
        let picture = self
            .prediction
            .as_ref()
            .filter(|_| predicted)
            .map_or(&self.picture, |prediction| &prediction.picture);
        let remember = phase == ExecutionPhase::Retained && self.run_ahead.is_none();
        if !remember {
            self.display.invalidate();
        }
        self.display.compose(picture, self.presentation, remember);
    }
}

impl OptionSet for GbSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        match key {
            PALETTE => Some(match self.presentation.palette {
                GbPalette::Green => "green",
                GbPalette::PocketGrey => "pocket",
                GbPalette::Custom(_) => "custom",
            }),
            CORRECTION => Some(match self.presentation.correction {
                GbLcdCorrection::Off => "off",
                GbLcdCorrection::Cgb => "cgb",
                GbLcdCorrection::Agb => "agb",
            }),
            BLEND => Some(match self.presentation.blend {
                0 => "off",
                128 => "half",
                _ => "custom",
            }),
            RUN_AHEAD => Some(match self.run_ahead.map(core::num::NonZeroU8::get) {
                None => "0",
                Some(1) => "1",
                _ => "2",
            }),
            _ => None,
        }
    }
}

pub(super) fn option_schema() -> Vec<OptionDef> {
    let presentation = EnhancementClass::FinalPresentation;
    vec![
        option(
            PALETTE,
            "Monochrome palette",
            &[("green", "Green"), ("pocket", "Pocket grey")],
            presentation,
        ),
        option(
            CORRECTION,
            "LCD colour correction",
            &[
                ("off", "Off"),
                ("cgb", "Game Boy Color"),
                ("agb", "Game Boy Advance"),
            ],
            presentation,
        ),
        option(
            BLEND,
            "Frame blending",
            &[("off", "Off"), ("half", "50%")],
            presentation,
        ),
        option(
            RUN_AHEAD,
            "Run-ahead",
            &[("0", "Off"), ("1", "One frame"), ("2", "Two frames")],
            EnhancementClass::MachineAltering,
        ),
    ]
}

fn option(
    key: &str,
    label: &str,
    values: &[(&str, &str)],
    enhancement: EnhancementClass,
) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: alloc::string::String::new(),
        category: None,
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: values[0].0.into(),
        takes_effect_on_load: false,
        enhancement: Some(enhancement),
    }
}

impl PortSet for GbSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.pad } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(1)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port == 0 && device == 1 {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl MemoryMap for GbSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const fn work(len: u64) -> MemoryDescriptor {
            MemoryDescriptor {
                space: AddressSpace(0),
                start: 0,
                len,
                read_only: true,
                big_endian: false,
            }
        }
        // The memory view is physical WRAM in bank order.
        const COLOR: [MemoryDescriptor; 1] = [work(0x8000)];
        const MONO: [MemoryDescriptor; 1] = [work(0x2000)];
        if self.system.gb_profile().is_color() {
            &COLOR
        } else {
            &MONO
        }
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then(|| self.system.gb_wram())
    }
}

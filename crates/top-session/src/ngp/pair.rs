// SPDX-License-Identifier: MPL-2.0
//! Two Pocket panels on the same timeline. Seat A sets the presentation
//! cadence. Each panel keeps its own raster, including changes to REF.
//! The live copies of both flash arrays and battery RAM travel in the
//! joint File. Neither seat writes back to a standalone profile.

use super::{
    AudioSink, AvInfo, Box, ControlError, CoreInfo, CoreSession, EventError, FPS, FrameOutputs,
    FrameRef, HEIGHT, HostEvent, HostEventKind, Input, IntegrityReport, JOYPAD, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, Ngp, NgpExt, NonZeroU64, OptionCategory, OptionDef,
    OptionSet, PCM_RATE, PIXELS, PcmBatch, PixelFormat, PortDevice, PortSet, Probe, ResetKind,
    RunControl, RunOutcome, SessionCaps, Slot, StateContext, StateError, StateSink, StateSource,
    StateToken, StopReason, System, Time, VIDEO_WIDTH, Vec, VideoOut, WIDTH, av, event_error,
    pad_bits, persist, ratio, settle, vec,
};
use crate::state::{file_error, positional_error};
pub use top_core::ngp::pair::NgpSeat;
use top_core::{
    Play,
    ngp::pair::{NgpPair, NgpPairMachine},
};

/// Select the audible seat at the current cut (`a` or `b`).
pub const NGP_AUDIO_FOCUS_KEY: &str = "ngp.link.audio";

const SEATS: [NgpSeat; 2] = [NgpSeat::A, NgpSeat::B];

pub struct NgpPairSession {
    system: Box<System<NgpPair>>,
    recovery: Box<Slot<NgpPairMachine>>,
    focus: NgpSeat,
    schema: [OptionDef; 1],
    panel: Vec<u32>,
    pixels: Vec<[u8; 4]>,
    info: CoreInfo,
    pad: [PortDevice; 1],
}

impl NgpPairSession {
    /// Start two fresh boards, each resolved with its own image, RTC and saves
    /// by [`Ngp::boot`]. Like the single-board session, press Power for stock
    /// firmware. Project test boots enter the program directly.
    ///
    /// # Errors
    /// Refuses a running board, an external peer, a full startup queue or
    /// the HLE BIOS, which has no implementation of the serial calls.
    pub fn from_seats(
        mut seats: [System<Ngp>; 2],
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        for seat in &mut seats {
            if seat.ngp_hle() {
                return Err(StateError::Unsupported);
            }
            if !seat.ngp_synthetic() {
                let down = persist::POWER_ON_TICKS;
                for (at, pressed) in [(down, true), (down + persist::RELEASE_TICKS, false)] {
                    seat.submit_ngp(Time::ngp(at), Input::Power(pressed))
                        .map_err(|_| StateError::Invalid)?;
                }
            }
        }
        let system = Box::new(NgpPair::from_seats(seats, instance).map_err(positional_error)?);
        Ok(Self {
            recovery: Box::new(system.slot()),
            system,
            focus: NgpSeat::A,
            schema: [crate::settings::pair_audio_focus(NGP_AUDIO_FOCUS_KEY)],
            panel: vec![0; PIXELS],
            pixels: vec![[0; 4]; 2 * PIXELS],
            info: CoreInfo {
                name: "TopEmu · Neo Geo Pocket Link".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Neo Geo Pocket".into(), "Neo Geo Pocket Color".into()],
                content_types: vec!["cartridge".into()],
            },
            pad: [PortDevice {
                id: JOYPAD,
                label: "Neo Geo Pocket pad".into(),
            }],
        })
    }

    #[must_use]
    pub fn system(&self) -> &System<NgpPair> {
        &self.system
    }

    #[must_use]
    pub fn cut(&self) -> Time {
        self.system.cut()
    }

    /// The focus is presentation state. Changing it never changes the guest timeline.
    pub const fn set_audio_focus(&mut self, seat: NgpSeat) {
        self.focus = seat;
    }

    #[must_use]
    pub const fn audio_focus(&self) -> NgpSeat {
        self.focus
    }

    /// # Errors
    /// Reports invalid times or pad bits and refused board events.
    pub fn submit_input(
        &mut self,
        seat: NgpSeat,
        at: Time,
        input: Input,
    ) -> Result<(), EventError> {
        self.system
            .submit_ngp_pair(seat, at, input)
            .map_err(event_error)
    }

    /// Run to any common exclusive cut, including inside a transmission.
    /// # Errors
    /// Reports the retained cut and the reason either board stopped.
    pub fn advance_to(
        &mut self,
        target: Time,
        audio: Option<&mut dyn AudioSink>,
    ) -> Result<(), StopReason> {
        let outcome = if let Some(sink) = audio {
            self.system.run_ngp_pair_with_audio(
                target,
                &mut self.recovery,
                self.focus,
                &mut Focused(sink),
            )
        } else {
            self.system.run_until(&mut Play, target, &mut self.recovery)
        };
        settle(self.cut(), target, outcome)
    }

    /// # Errors
    /// Refuses a provisional cut.
    pub fn state_hash(&mut self) -> Result<top_state::StateHash, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }

    fn compose(&mut self) -> FrameRef<'_> {
        for (i, seat) in SEATS.into_iter().enumerate() {
            self.system.ngp_pair_xrgb8888(seat, &mut self.panel);
            for (row, panel) in self
                .pixels
                .chunks_exact_mut(2 * VIDEO_WIDTH)
                .zip(self.panel.chunks_exact(VIDEO_WIDTH))
            {
                for (dst, word) in row[i * VIDEO_WIDTH..].iter_mut().zip(panel) {
                    *dst = word.to_ne_bytes();
                }
            }
        }
        FrameRef {
            pixels: self.pixels.as_flattened(),
            width: WIDTH * 2,
            height: HEIGHT,
            pitch: WIDTH * 8,
            format: PixelFormat::Xrgb8888,
            aspect: ratio(40, 19),
            field: None,
        }
    }
}

struct Focused<'a>(&'a mut dyn AudioSink);

impl av::AudioSink for Focused<'_> {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        self.0.push(PcmBatch {
            first: batch.first,
            frames: batch.frames,
            rate: PCM_RATE,
        });
    }
}

impl CoreSession for NgpPairSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        static CAPS: SessionCaps = SessionCaps {
            probe: false,
            layers: false,
            timestamped_input: true,
            managed_states: false,
            determinism_claim: true,
            preserves_state_on_load_failure: true,
        };
        &CAPS
    }

    fn av_info(&self) -> AvInfo {
        AvInfo {
            width: WIDTH * 2,
            height: HEIGHT,
            max_width: WIDTH * 2,
            max_height: HEIGHT,
            aspect: ratio(40, 19),
            fps: FPS,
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
        match ev.kind {
            HostEventKind::Pad { port, buttons } => {
                let seat = match port {
                    0 => NgpSeat::A,
                    1 => NgpSeat::B,
                    _ => return Err(EventError::Unsupported),
                };
                self.submit_input(seat, at, Input::Pad(pad_bits(buttons)))
            }
            HostEventKind::Option { key, value }
                if at == self.cut() && key == NGP_AUDIO_FOCUS_KEY =>
            {
                self.set_audio_focus(match value.as_str() {
                    "a" => NgpSeat::A,
                    "b" => NgpSeat::B,
                    _ => return Err(EventError::Unsupported),
                });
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
        out.video = VideoOut::None;
        let target = self.system.ngp_pair_field_end(NgpSeat::A);
        if let Err(stop) = self.advance_to(target, ctl.audio.then_some(&mut *out.audio)) {
            return RunOutcome::Stopped(stop);
        }
        if ctl.video {
            out.video = VideoOut::Software(self.compose());
        }
        RunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        _: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&self.system.save_ngp_pair().map_err(file_error)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, _: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.system.load_ngp_pair(bytes).map_err(file_error)?;
        Ok(())
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, _: ResetKind) -> Result<(), EventError> {
        Err(EventError::Unsupported)
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }
}

impl PortSet for NgpPairSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.pad } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(JOYPAD)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl OptionSet for NgpPairSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.schema
    }

    fn value(&self, key: &str) -> Option<&str> {
        (key == NGP_AUDIO_FOCUS_KEY).then_some(match self.focus {
            NgpSeat::A => "a",
            NgpSeat::B => "b",
        })
    }
}

impl MemoryMap for NgpPairSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

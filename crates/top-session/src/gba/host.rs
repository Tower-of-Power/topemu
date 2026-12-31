// SPDX-License-Identifier: MPL-2.0
//! Common host entry points for the standalone GBA session.

use top_core::gba::{
    CardId, CartInput, GbaContent, GbaCut, GbaDebugExt, GbaDebugView, GbaExt, GbaInput, GbaRegion,
    InputError, KeyMask, SensorSample, U12,
};
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, DevicePath, EventError,
    ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch,
    PortDevice, PortSet, Probe, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext,
    StateError, StateSink, StateSource, StateToken, VideoOut, controls::admit_path,
};

use super::{ASPECT, FPS, FRAME_HEIGHT, FRAME_WIDTH, GbaSession, JOYPAD, PCM_RATE};
use crate::verify::{check_live_event, check_live_port};

/// Convert the shared host pad layout to the GBA's active-high key mask.
#[must_use]
pub fn gba_keys_from_host_buttons(buttons: u16) -> KeyMask {
    let order = [8, 0, 2, 3, 7, 6, 4, 5, 11, 10];
    let mut keys = 0;
    for (out, input) in order.into_iter().enumerate() {
        keys |= ((buttons >> input) & 1) << out;
    }
    KeyMask::new(keys).unwrap_or_default()
}

impl GbaSession {
    /// An event from the player or, if `fed`, from the movie of a
    /// verification. Under a claim only that movie brings a sensor sample, a
    /// card or a clock change.
    pub(super) fn accept_event(&mut self, ev: &HostEvent, fed: bool) -> Result<(), EventError> {
        let at = ev
            .at
            .map_or(Ok(self.cut()), GbaCut::try_from)
            .map_err(|_| EventError::Unsupported)?;
        let input = match ev.kind {
            HostEventKind::Pad { port: 0, buttons } => {
                GbaInput::Keys(gba_keys_from_host_buttons(buttons))
            }
            HostEventKind::GbaSensors {
                seat: 0,
                solar,
                gyro_z,
                tilt_x,
                tilt_y,
            } => GbaInput::Cartridge(CartInput::Sensors(SensorSample {
                solar,
                gyro_z: U12::new(gyro_z).ok_or(EventError::Unsupported)?,
                tilt_x: U12::new(tilt_x).ok_or(EventError::Unsupported)?,
                tilt_y: U12::new(tilt_y).ok_or(EventError::Unsupported)?,
            })),
            // The event names the card. Its data has to be here already.
            HostEventKind::GbaCardSwipe {
                seat: 0,
                len,
                sha256,
            } => {
                let card = CardId { len, sha256 };
                if !self.system.gba_has_card(card) {
                    return Err(EventError::Unsupported);
                }
                GbaInput::Cartridge(CartInput::CardScan(card))
            }
            HostEventKind::Reset(ResetKind::Soft) => GbaInput::Reset,
            HostEventKind::Clock { path, act } => {
                admit_path(self.cut().into(), ev.at, path)?;
                if path != DevicePath::CONSOLE {
                    return Err(EventError::Unsupported);
                }
                return if fed {
                    self.apply_clock(act)
                } else {
                    self.change_clock(act)
                };
            }
            _ => return Err(EventError::Unsupported),
        };
        let queued = if fed {
            self.next_input(at, input)
                .and_then(|input| self.system.queue_input(input))
        } else {
            self.push_input(at, input)
        };
        queued.map_err(|error| match error {
            InputError::OutsideTimeline | InputError::OutOfOrder => EventError::Past,
            InputError::QueueFull => EventError::Full,
            InputError::WrongSeat | InputError::UnsupportedInput => EventError::Unsupported,
        })
    }
}

impl CoreSession for GbaSession {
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
            width: FRAME_WIDTH,
            height: FRAME_HEIGHT,
            max_width: FRAME_WIDTH,
            max_height: FRAME_HEIGHT,
            aspect: ASPECT,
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
        Some(&self.levels)
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        check_live_event(self.active_integrity_claim(), &ev.kind, &[])?;
        self.accept_event(&ev, false)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let start = self.cut();
        let on_before = self.system.gba_motor_on_edges().unwrap_or_default();
        let mut stopped = false;
        let mut failed = false;
        if self.debugger.is_some() && ctl.phase == ExecutionPhase::Retained {
            match self.run_debug(GbaCut::new(u64::MAX)) {
                Ok(stop) => {
                    stopped = !stop.reasons.is_empty() || self.debugger_has_host_stop();
                }
                Err(_) => failed = true,
            }
        } else {
            failed = self
                .run_live_field(ctl.phase == ExecutionPhase::Retained)
                .is_err();
        }
        let complete = !failed && self.adopt_field().is_some();
        if complete && ctl.phase == ExecutionPhase::Retained {
            self.retained_cut = self.cut();
        }
        // Only retained fields publish a motor level, read before run-ahead
        // prediction moves the machine.
        if ctl.phase == ExecutionPhase::Retained && !failed {
            let strength = self.rumble_strength(start, on_before);
            self.set_rumble_level(strength);
        }
        let monitor = complete
            && ctl.phase == ExecutionPhase::Retained
            && self.debugger.as_mut().is_some_and(|mux| {
                if !mux.monitor.active() {
                    return false;
                }
                self.capture.monitor_pcm.clone_from(&self.capture.pcm);
                mux.monitor
                    .overlay(self.capture.first_pcm, &mut self.capture.monitor_pcm);
                true
            });
        if !failed && ctl.audio && complete && !self.capture.pcm.is_empty() {
            out.audio.push(PcmBatch {
                first: self.capture.first_pcm,
                rate: PCM_RATE,
                frames: if monitor {
                    &self.capture.monitor_pcm
                } else {
                    &self.capture.pcm
                },
            });
        }
        let predicted = complete
            && !stopped
            && ctl.video
            && ctl.phase == ExecutionPhase::Retained
            && self.predict() == Ok(true);
        if ctl.phase != ExecutionPhase::Retained {
            self.cadence = None;
        }
        if ctl.video && complete {
            let picture = if predicted {
                &self.predicted
            } else {
                &self.picture
            };
            let frame = if ctl.phase == ExecutionPhase::Retained {
                self.display.compose(picture, self.presentation);
                self.display.frame()
            } else {
                None
            };
            out.video = frame
                .or_else(|| picture.frame())
                .map_or(VideoOut::None, VideoOut::Software);
        }
        if failed || stopped || !complete {
            return RunOutcome::Stopped(self.debug_stop_reason(complete));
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

    fn take_guest_diagnostics(&mut self) -> alloc::vec::Vec<top_host_api::guest::GuestDiagnostic> {
        self.faults
            .as_mut()
            .map_or_else(alloc::vec::Vec::new, super::faults::Faults::drain)
    }

    fn integrity(&self) -> IntegrityReport {
        self.integrity_report()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        if self.debugger_permitted() {
            Some(self)
        } else {
            None
        }
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for GbaSession {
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

impl PortSet for GbaSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.ports } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(JOYPAD)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        check_live_port(self.active_integrity_claim())?;
        if port == 0 && device == JOYPAD {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

pub(super) fn memory_descriptors(content: GbaContent) -> [MemoryDescriptor; 3] {
    let len = match content {
        GbaContent::Cartridge(media) => media.len,
        _ => 0,
    };
    [
        MemoryDescriptor {
            space: AddressSpace(0),
            start: 0x0200_0000,
            len: 256 * 1024,
            read_only: false,
            big_endian: false,
        },
        MemoryDescriptor {
            space: AddressSpace(1),
            start: 0x0300_0000,
            len: 32 * 1024,
            read_only: false,
            big_endian: false,
        },
        MemoryDescriptor {
            space: AddressSpace(2),
            start: 0x0800_0000,
            len,
            read_only: true,
            big_endian: false,
        },
    ]
}

impl MemoryMap for GbaSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &self.memory
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        let region = *[GbaRegion::Ewram, GbaRegion::Iwram, GbaRegion::Rom].get(region)?;
        match self.system.debug_view(region) {
            GbaDebugView::Raw(bytes) => Some(bytes),
            GbaDebugView::Io(_) => None,
        }
    }
}

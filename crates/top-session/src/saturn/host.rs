// SPDX-License-Identifier: MPL-2.0
//! Portable no-disc session. The reset switch is a held console control.
//! Only a power cycle replaces the machine, retaining the live battery.

use core::num::NonZeroU64;

use top_core::saturn::SaturnExt;
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, DevicePath, EventError, ExecutionReport, FrameOutputs,
    HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor,
    MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch, PortSet, Probe, Ratio, ResetKind,
    RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource,
    StateToken, VideoOut, controls::admit_path,
};
use top_time::SaturnStandard;

use super::{ASPECT, MAX_HEIGHT, MAX_WIDTH, SaturnSession};
use crate::{
    save_set::Lineage,
    state::{file_error, positional_error},
    system::SAMPLE_RATE,
};

fn lineage(context: StateContext) -> Result<Lineage, StateError> {
    match context {
        StateContext::File | StateContext::SameBinary => Ok(Lineage::Foreign),
        StateContext::SameInstance => Ok(Lineage::Retained),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

impl SaturnSession {
    /// Hash the machine at the published cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn state_hash(&mut self) -> Result<top_state::StateHash, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }
}

impl CoreSession for SaturnSession {
    fn execution(&self) -> Option<ExecutionReport> {
        Some(ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &SessionCaps {
            probe: true,
            layers: false,
            timestamped_input: false,
            managed_states: false,
            determinism_claim: true,
            preserves_state_on_load_failure: true,
        }
    }

    fn av_info(&self) -> AvInfo {
        let machine = self.system.machine();
        AvInfo {
            width: 320,
            height: match machine.timebase().standard() {
                SaturnStandard::Ntsc => 240,
                SaturnStandard::Pal => 288,
            },
            max_width: MAX_WIDTH,
            max_height: MAX_HEIGHT,
            aspect: ASPECT,
            fps: Ratio {
                numerator: self.ticks_per_second().get(),
                denominator: NonZeroU64::new(machine.field_ticks()).expect("nonzero field"),
            },
            sample_rate: Ratio {
                numerator: u64::from(SAMPLE_RATE),
                denominator: NonZeroU64::MIN,
            },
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

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if let HostEventKind::Reset(kind) = event.kind {
            admit_path(self.cut(), event.at, DevicePath::CONSOLE)?;
            return self.reset(kind);
        }
        self.accept_event(&event)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        match self.advance(self.next_field, ctl.phase, ctl.video) {
            Ok((frame, pcm)) => {
                if ctl.audio && !pcm.frames.is_empty() {
                    out.audio.push(PcmBatch {
                        first: pcm.first,
                        rate: Ratio {
                            numerator: u64::from(pcm.rate),
                            denominator: NonZeroU64::MIN,
                        },
                        frames: pcm.frames,
                    });
                }
                out.video = frame.map_or(VideoOut::None, VideoOut::Software);
                RunOutcome::FrameDone
            }
            Err(stop) => RunOutcome::Stopped(stop),
        }
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        lineage(ctx)?;
        sink.write(&self.save_file().map_err(file_error)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.restore(bytes, lineage(ctx)?).map_err(file_error)?;
        Ok(())
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        if kind == ResetKind::Soft {
            return Err(EventError::Unsupported);
        }
        let next = self
            .system
            .saturn_power_cycle()
            .map_err(|_| EventError::Refused)?;
        self.persistence.power_cycle(&self.system, &next);
        self.system = next;
        *self.recovery = self.system.slot();
        self.next_field = 0;
        Ok(())
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for SaturnSession {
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

impl MemoryMap for SaturnSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

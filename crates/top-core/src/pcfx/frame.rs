// SPDX-License-Identifier: MPL-2.0
//! Exclusive field cuts and native video and PCM delivery.

use top_bus::av::{
    Aperture, FieldInfo, FieldPrefix, FieldWriter, FrameSink, Parity, VideoStandard,
};
use top_time::{PcfxTimebase, Time};

use super::{Pcfx, RUN_HORIZON, machine::TABLE};
use crate::{Exec, Execution, RunOutcome, System};

/// A predicted field. Keep this value and the output prefix across stops.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxField {
    pub start: Time,
    pub target: Time,
    aligned: bool,
    index: u64,
    parity: Parity,
    reset: u64,
}

impl PcfxField {
    /// Predicted parity for a sink that retains a woven picture.
    #[must_use]
    pub const fn parity(self) -> Parity {
        self.parity
    }

    /// Whether the interval opens on a field boundary (or at power-on).
    #[must_use]
    pub const fn aligned(self) -> bool {
        self.aligned
    }
}

/// A sink capable of rewinding both A/V streams during stop discovery.
pub trait PcfxOutput: FrameSink {
    type Mark: Copy;
    fn mark(&self) -> Self::Mark;
    fn rewind(&mut self, mark: Self::Mark);
}

impl PcfxOutput for () {
    type Mark = ();
    fn mark(&self) {}
    fn rewind(&mut self, (): ()) {}
}

impl PcfxOutput for FieldWriter<'_> {
    type Mark = FieldPrefix;

    fn mark(&self) -> FieldPrefix {
        self.prefix()
    }
    fn rewind(&mut self, mark: FieldPrefix) {
        self.resume(mark);
    }
}

impl System<Pcfx> {
    #[must_use]
    pub fn pcfx_field(&self) -> PcfxField {
        let start = self.cut();
        let bus = &self.machine.sys.bus;
        let timing = bus.video;
        let starts_at_wrap = start.edge == timing.wrap;
        let (target, index, parity) = if starts_at_wrap {
            let (duration, parity) = super::video::next_field(&bus.encoder);
            (start.edge + duration, timing.index + 1, parity)
        } else {
            (timing.wrap, timing.index, bus.encoder.parity())
        };
        PcfxField {
            start,
            target: Time::pcfx(target.min(RUN_HORIZON)),
            aligned: starts_at_wrap || start.edge == 0,
            index,
            parity,
            reset: timing.reset,
        }
    }

    #[must_use]
    pub fn next_frame_cut(&self) -> Time {
        self.pcfx_field().target
    }

    #[must_use]
    pub const fn pcfx_pcm_index(&self) -> u64 {
        self.machine.sys.mixer.index()
    }

    #[must_use]
    pub fn pcfx_field_info(&self, field: PcfxField) -> Option<FieldInfo> {
        let end = self.cut().edge;
        let bus = &self.machine.sys.bus;
        let timing = bus.video;
        if end <= field.start.edge || (end != field.target.edge && end != timing.wrap) {
            return None;
        }
        let aligned = field.aligned
            && timing.wrap == end
            && field.reset == timing.reset
            && field.index == timing.index;
        Some(FieldInfo {
            index: field.index,
            complete: aligned,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: field.start.edge,
            end,
            parity: field.parity,
            aligned,
            start_cut: None,
        })
    }

    /// Run to the selected field target, cutting sooner if reset creates an earlier wrap.
    pub fn run_pcfx_field<X: Exec>(
        &mut self,
        exec: &mut X,
        field: PcfxField,
        sink: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason> {
        if PcfxTimebase
            .reference_bounds(field.start, self.cut())
            .is_none()
        {
            return RunOutcome::InvalidTarget;
        }
        self.run_pcfx_output(exec, field.target, sink, true)
    }

    /// Advance to an arbitrary exclusive cut with canonical A/V output.
    pub fn run_pcfx_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        sink: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason> {
        self.run_pcfx_output(exec, target, sink, false)
    }

    fn run_pcfx_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        sink: &mut impl FrameSink,
        field: bool,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason> {
        use crate::Composition;
        let from = self.cut();
        if Pcfx::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if exec.stopping() {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self.machine.canonical() {
            return RunOutcome::StateError(error);
        }
        if from == target {
            return RunOutcome::Reached(from);
        }
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        run.from = from.edge;
        if let Err((cut, fault)) = self.machine.sys.run_av(&mut run, sink, field) {
            self.machine.set_cut(cut);
            return fault.outcome(cut);
        }
        let cut = Time::pcfx(run.stop_at);
        self.machine.set_cut(cut);
        RunOutcome::Reached(cut)
    }
}

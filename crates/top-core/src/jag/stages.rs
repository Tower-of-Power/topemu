// SPDX-License-Identifier: MPL-2.0
//! Marks where a field spends its host time, for the performance panel.
//!
//! The 68000, the GPU, the DSP, the blitter and the Object Processor each have
//! a stage. The rest stays in the enclosing `Scheduler` stage: arbitration, bus
//! effects, raster, scanout, Jerry's peripherals, the CD drive and the ports.
//!
//! The schedule visits every component on almost every system clock, mostly
//! to find nothing due. A mark on such a visit would cost more than the visit,
//! so a stage opens only on an edge where its component has work. Plain Play
//! runs with the empty hooks, which erase the test and the mark.

use core::cell::Cell;
use top_jrisc::{Cpu, Variant};

use crate::profile::{Hooks, SampleCallbacks, Stage};

/// Open `stage` while measuring, if `works` says the component has work.
pub(super) fn enter<H: Hooks>(
    hooks: H,
    stage: Stage,
    works: impl FnOnce() -> bool,
) -> Option<H::Guard> {
    (!hooks.is_noop() && works()).then(|| hooks.scope(stage))
}

/// Open the stage of a JRISC core that is not stopped and drained.
pub(super) fn enter_risc<H: Hooks>(hooks: H, core: &Cpu) -> Option<H::Guard> {
    enter(hooks, risc(core.variant()), || !core.can_skip_idle_clocks())
}

pub(super) const fn risc(variant: Variant) -> Stage {
    match variant {
        Variant::Gpu => Stage::JagGpu,
        Variant::Dsp => Stage::JagDsp,
    }
}

/// Jaguar's component scopes are siblings, each surrounded by the scheduler.
/// Count a whole pair of boundaries at entry. An unselected clock then needs
/// no parent stack, host callback or accounting on exit. Work stays exact.
pub(super) struct Samples {
    callbacks: SampleCallbacks,
    segments: [Cell<u64>; Stage::ALL.len()],
    work: [Cell<u64>; Stage::ALL.len()],
    remaining: Cell<u32>,
    sequence: Cell<u32>,
    scheduler: Cell<bool>,
}

impl Samples {
    pub(super) fn new(callbacks: SampleCallbacks) -> Self {
        Self {
            callbacks,
            segments: [const { Cell::new(0) }; Stage::ALL.len()],
            work: [const { Cell::new(0) }; Stage::ALL.len()],
            remaining: Cell::new(0),
            sequence: Cell::new(0),
            scheduler: Cell::new(false),
        }
    }

    pub(super) fn finish(self) {
        if self.scheduler.get() {
            (self.callbacks.boundary)(Stage::Scheduler, false);
        }
        // One gap before the first component and one after each component.
        let gaps = 1 + self.segments.iter().map(Cell::get).sum::<u64>();
        self.segments[Stage::Scheduler as usize].set(gaps);
        for stage in Stage::ALL {
            let count = self.segments[stage as usize].get();
            let work = self.work[stage as usize].get();
            if count != 0 || work != 0 {
                (self.callbacks.totals)(stage, count, work);
            }
        }
    }
}

pub(super) struct Timed {
    boundary: fn(Stage, bool),
    stage: Stage,
}

impl Drop for Timed {
    #[inline]
    fn drop(&mut self) {
        // Time the immediately following bus/scheduler gap as well.
        (self.boundary)(self.stage, true);
    }
}

impl Hooks for &Samples {
    type Guard = Option<Timed>;

    #[inline]
    fn scope(self, stage: Stage) -> Self::Guard {
        let segments = &self.segments[stage as usize];
        let first = segments.get() == 0;
        segments.set(segments.get() + 1);
        let remaining = self.remaining.get();
        if remaining == 0 {
            // Vary the stride as in SampleState to avoid locking to a device
            // period. Always include a short-lived component's first visit.
            let sequence = self.sequence.get().wrapping_add(0x9e37_79b9);
            self.sequence.set(sequence);
            self.remaining.set(128 + (sequence >> 24));
        } else {
            self.remaining.set(remaining - 1);
        }
        let sample = remaining == 0 || first;
        if self.scheduler.replace(sample) || sample {
            (self.callbacks.boundary)(Stage::Scheduler, sample);
        }
        if !sample {
            return None;
        }
        Some(Timed {
            boundary: self.callbacks.boundary,
            stage,
        })
    }

    #[inline]
    fn work(self, stage: Stage, count: u64) {
        let work = &self.work[stage as usize];
        work.set(work.get() + count);
    }
}

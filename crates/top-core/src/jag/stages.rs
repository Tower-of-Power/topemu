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

use top_jrisc::{Cpu, Variant};

use crate::profile::{Hooks, Stage};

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

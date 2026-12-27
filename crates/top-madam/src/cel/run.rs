// SPDX-License-Identifier: MPL-2.0
//! The CEL engine alone on the bus, for a schedule that runs nothing beside it
//! (ADR-0026).
//!
//! [`Madam::run_cel_alone`] takes the same steps, at the same ticks, as a host
//! that asks for each beat: commit, yield, internal edge, next grant. It only
//! saves the way back to the host between two beats, so whatever watches
//! single beats (a debug tap or a draw list) keeps the long way. A profiler
//! can time the batch and count committed beats from [`CelRun`].

use top_state::MemBlock;

use super::{CelCommitOutcome, CelPhase};
use crate::Madam;

/// What holds still while the engine runs alone.
#[derive(Clone, Copy, Debug)]
pub struct CelWindow {
    /// First tick of the window.
    pub from: u64,
    /// First tick after the window.
    pub end: u64,
    /// First tick at which a RAM beat may take the bus.
    pub bus_free: u64,
    /// Ticks of one B clock.
    pub bus_period: u64,
    /// Ticks of one CPU bus cycle, for [`Madam::yield_cel_to_cpu`].
    pub cpu_cycle: u64,
    /// CLIO's FIQ level.
    pub fiq: bool,
}

/// What a run did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CelRun {
    /// Bus time granted.
    pub taken: u64,
    /// RAM beats committed, a CCB fetch being one.
    pub beats: u64,
}

impl Madam {
    /// Tick of the engine's next step from `cursor` on.
    #[inline]
    fn next_cel_step(&self, cursor: u64, bus_free: u64) -> Option<u64> {
        let state = &self.state;
        if let Some(effect) = state.cel_effect {
            return Some(effect);
        }
        let due = cursor.max(state.cel_ready_at);
        match state.cel_phase {
            CelPhase::Idle => None,
            CelPhase::SetupWait | CelPhase::EndCcb => Some(due),
            CelPhase::FetchCcb if state.cel_ccb_addr == 0 => Some(due),
            CelPhase::FetchCcb | CelPhase::ScanPixel => Some(due.max(bus_free)),
        }
    }

    /// Runs the engine through the window. `idle` says whether the CPU leaves
    /// a pause at that tick alone; `step` hears of every pixel step granted
    /// on time, with its end and whether it takes a beat.
    #[must_use]
    pub fn run_cel_alone(
        &mut self,
        window: CelWindow,
        dram: &mut MemBlock,
        vram: &mut MemBlock,
        idle: impl Fn(u64) -> bool,
        mut step: impl FnMut(u64, u64, bool),
    ) -> CelRun {
        let CelWindow {
            bus_period, fiq, ..
        } = window;
        let mut run = CelRun::default();
        let mut cursor = window.from;
        while let Some(at) = self
            .next_cel_step(cursor, window.bus_free)
            .filter(|&at| at < window.end)
        {
            if self.state.cel_effect.is_some() {
                let outcome = self.commit_cel(at, bus_period, dram, vram, None);
                run.beats += u64::from(!matches!(outcome, CelCommitOutcome::None));
            }
            self.yield_cel_to_cpu(at, window.cpu_cycle, || idle(at));
            let _ = self.advance_cel_internal_with_fiq(at, fiq);
            if self.cel_active() && self.state.active_dma_effect().is_none() {
                let ready = self.state.cel_ready_at;
                let scanning = self.state.cel_phase == CelPhase::ScanPixel;
                let granted = self.grant_cel(at, bus_period, dram, vram, false);
                if scanning && ready <= at {
                    let end = self.state.cel_effect.unwrap_or(self.state.cel_ready_at);
                    step(at, end, granted);
                }
                if granted {
                    run.taken += self.state.cel_effect.map_or(0, |end| end - at);
                } else if ready <= at {
                    // A pixel without a beat. Its pause is the CPU's too.
                    self.yield_cel_to_cpu(at, window.cpu_cycle, || idle(at));
                }
                if self.state.cel_phase == CelPhase::EndCcb {
                    let _ = self.advance_cel_internal_with_fiq(at, fiq);
                }
            }
            cursor = at + 1;
        }
        run
    }
}

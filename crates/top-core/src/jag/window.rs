// SPDX-License-Identifier: MPL-2.0
//! Speculative RISC clocks for the unobserved board scheduler. A window
//! publishes only its committed SRAM rows. Effects and IRQ delivery first
//! reconcile the accessed core to the appropriate side of the event edge.

use top_jrisc::{Cpu, DirtySram, LocalStop, LocalUndo, Variant};
use top_state::MemBlock;

use super::{
    board::{Board, sync_risc_word},
    bus::{Arbiter, deadline},
};

const WINDOW_CLOCKS: u64 = 128;

#[derive(Clone, Copy)]
pub(super) struct WindowLimit {
    pub at: u64,
    pub target: u64,
    pub certified: u64,
    pub period: u64,
}

struct Span {
    start: u64,
    end: u64,
    advanced: u64,
    stop: LocalStop,
    reversible: bool,
    held_rank: Option<u8>,
    dirty: DirtySram,
}

pub(super) struct Window {
    span: Option<Span>,
    ordinary_at: Option<u64>,
    undo: LocalUndo,
    rollbacks: u32,
    #[cfg(feature = "jag-play-stats")]
    pub stats: super::RiscPlayStats,
}

impl Window {
    fn new() -> Self {
        Self {
            span: None,
            ordinary_at: None,
            undo: LocalUndo::default(),
            rollbacks: 0,
            #[cfg(feature = "jag-play-stats")]
            stats: super::RiscPlayStats::default(),
        }
    }

    /// This span includes the requested system edge.
    pub fn covers(&self, at: u64) -> bool {
        self.span.as_ref().is_some_and(|span| at < span.end)
    }

    // A window ends before any instruction tick in a different fetch
    // region. At the transition edge itself the live state is authoritative.
    pub fn rank_at(&self, after: u64, cpu: &Cpu) -> Option<u8> {
        if let Some(span) = self.span.as_ref().filter(|span| after < span.end) {
            span.held_rank
        } else {
            Self::held_rank(cpu)
        }
    }

    fn held_rank(cpu: &Cpu) -> Option<u8> {
        cpu.holds_external_fetch().then_some(match cpu.variant() {
            Variant::Gpu => 9,
            Variant::Dsp => 7,
        })
    }

    fn mirror(cpu: &Cpu, ram: &mut MemBlock, dirty: &DirtySram) {
        let base = cpu.variant().sram_base();
        for row in dirty.rows() {
            sync_risc_word(cpu, ram, base + row * 4);
        }
    }

    fn reconcile(&mut self, cpu: &mut Cpu, ram: &mut MemBlock, at: u64, period: u64) {
        let Some(span) = self.span.take() else {
            return;
        };
        debug_assert!(at >= span.start && at <= span.end);
        if span.stop == LocalStop::WaitingGateway && at >= span.advanced {
            let clocks = (at - span.advanced) / period;
            cpu.advance_gateway_wait_clocks(clocks);
            #[cfg(feature = "jag-play-stats")]
            {
                self.stats.gateway_sleep_ticks += clocks;
            }
            Self::mirror(cpu, ram, &span.dirty);
        } else if at == span.end {
            Self::mirror(cpu, ram, &span.dirty);
            self.ordinary_at = (span.stop != LocalStop::Deadline).then_some(at);
        } else {
            self.rollbacks = self.rollbacks.saturating_add(1);
            assert!(
                span.reversible,
                "a board event crossed the certified RISC window"
            );
            cpu.undo_local(&mut self.undo);
            let until = cpu.now() + (at - span.start) / period;
            #[cfg(feature = "jag-play-stats")]
            {
                self.stats.rollbacks += 1;
                self.stats.replayed_ticks += until - cpu.now();
            }
            let prefix = cpu.run_local(until);
            debug_assert_eq!((prefix.now, prefix.stop), (until, LocalStop::Deadline));
            Self::mirror(cpu, ram, &prefix.dirty);
        }
    }

    fn prepare(
        &mut self,
        cpu: &mut Cpu,
        ram: &mut MemBlock,
        limit: WindowLimit,
        host_busy: bool,
    ) -> u64 {
        let WindowLimit {
            at,
            target,
            certified,
            period,
        } = limit;
        if let Some(span) = &self.span {
            if at < span.end {
                return span.end;
            }
            self.reconcile(cpu, ram, at, period);
        }
        if host_busy || self.ordinary_at == Some(at) {
            return at;
        }
        if cpu.can_skip_idle_clocks() {
            return target;
        }
        if let Some(stop) = cpu.local_stop_now() {
            #[cfg(feature = "jag-play-stats")]
            self.stats.record_stop(stop, true);
            if stop == LocalStop::WaitingGateway {
                let end = deadline(at, target.saturating_sub(at).div_ceil(period), period);
                self.span = Some(Span {
                    start: at,
                    end,
                    advanced: at,
                    stop,
                    reversible: false,
                    held_rank: Self::held_rank(cpu),
                    dirty: DirtySram::default(),
                });
                return end;
            }
            self.ordinary_at = Some(at);
            return at;
        }
        let cap = match self.rollbacks {
            0..=3 => WINDOW_CLOCKS,
            4..=15 => 64,
            _ => 24,
        };
        let certified_clocks = certified.min(target).saturating_sub(at).div_ceil(period);
        let reversible = certified_clocks < 8;
        let clocks = if reversible {
            target.saturating_sub(at).div_ceil(period).min(cap)
        } else {
            certified_clocks.min(WINDOW_CLOCKS)
        };
        let start = cpu.now();
        let held_rank = Self::held_rank(cpu);
        let run = if reversible {
            cpu.run_local_reversible(start + clocks, &mut self.undo)
        } else {
            cpu.run_local_fenced(start + clocks)
        };
        #[cfg(feature = "jag-play-stats")]
        self.stats.record(
            &run,
            run.now - start,
            if reversible {
                self.undo.payload_bytes()
            } else {
                None
            },
        );
        let advanced = deadline(at, run.now - start, period);
        let end = if run.stop == LocalStop::WaitingGateway {
            deadline(at, target.saturating_sub(at).div_ceil(period), period)
        } else {
            advanced
        };
        if at == end {
            self.ordinary_at = Some(at);
        } else {
            self.span = Some(Span {
                start: at,
                end,
                advanced,
                stop: run.stop,
                reversible,
                held_rank,
                dirty: run.dirty,
            });
        }
        end
    }

    fn stable_until(&self, cpu: &Cpu, host_busy: bool, limit: WindowLimit) -> u64 {
        if let Some(span) = &self.span {
            return span.end.max(limit.at);
        }
        if !host_busy && cpu.can_skip_idle_clocks() {
            return limit.target;
        }
        limit.at
    }

    fn skip_idle(&self, cpu: &mut Cpu, clocks: u64) {
        if self.span.is_none() {
            cpu.advance_idle_clocks(clocks);
        }
    }
}

pub(super) struct RiscWindows {
    pub gpu: Window,
    pub dsp: Window,
    pub frontier: u64,
}

impl RiscWindows {
    pub fn new() -> Self {
        Self {
            gpu: Window::new(),
            dsp: Window::new(),
            frontier: 0,
        }
    }

    pub fn prepare(&mut self, board: &mut Board, mut limit: WindowLimit) {
        let certified = limit.certified;
        let busy = board.jerry.host_busy();
        if certified > limit.at {
            limit.certified = certified.min(self.dsp.stable_until(&board.jerry.dsp, busy, limit));
        }
        let gpu = self.gpu.prepare(
            &mut board.gpu,
            &mut board.gpu_ram,
            limit,
            board.gpu_host_busy,
        );
        limit.certified = certified.min(gpu);
        let dsp = self
            .dsp
            .prepare(&mut board.jerry.dsp, &mut board.jerry.ram, limit, busy);
        self.frontier = gpu.min(dsp);
    }

    pub fn sync(&mut self, board: &mut Board, variant: Variant, period: u64) {
        self.frontier = 0;
        let at = board.state.next_system;
        match variant {
            Variant::Gpu => self
                .gpu
                .reconcile(&mut board.gpu, &mut board.gpu_ram, at, period),
            Variant::Dsp => {
                self.dsp
                    .reconcile(&mut board.jerry.dsp, &mut board.jerry.ram, at, period);
            }
        }
    }

    pub fn sync_both(&mut self, board: &mut Board, period: u64) {
        self.sync(board, Variant::Gpu, period);
        self.sync(board, Variant::Dsp, period);
    }

    pub fn before_bus(&mut self, board: &mut Board, bus: &Arbiter, at: u64) {
        let host = bus.risc_effect_at(at);
        let response = bus.risc_response_at(at);
        if let Some(variant) = host {
            self.sync(board, variant, bus.period);
        }
        if let Some(variant) = response.filter(|variant| Some(*variant) != host) {
            self.sync(board, variant, bus.period);
        }
    }

    pub fn before_settle(&mut self, board: &mut Board, gpu_irq: u8, jerry_irq: u8, period: u64) {
        let jerry_work = jerry_irq != 0 || board.jerry.irq_work_pending(board.state.dint);
        if jerry_work {
            self.sync(board, Variant::Dsp, period);
        }
        if gpu_irq != 0 || (jerry_work && !board.state.dint) {
            self.sync(board, Variant::Gpu, period);
        }
    }

    pub fn skip_idle(&self, board: &mut Board, clocks: u64) {
        self.gpu.skip_idle(&mut board.gpu, clocks);
        self.dsp.skip_idle(&mut board.jerry.dsp, clocks);
        board.jerry.dsp.take_irq_clears();
    }
}

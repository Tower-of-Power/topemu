// SPDX-License-Identifier: MPL-2.0
//! Speculative RISC clocks for the unobserved board scheduler. A window
//! publishes only its committed SRAM rows. Effects and IRQ delivery first
//! reconcile the accessed core to the appropriate side of the event edge.

use top_jrisc::{Cpu, DirtySram, LocalStop, LocalUndo, Variant};
use top_state::MemBlock;

use super::{
    board::{Board, sync_risc_word},
    bus::deadline,
};

const WINDOW_CLOCKS: u64 = 128;

struct Span {
    start: u64,
    end: u64,
    stop: LocalStop,
    undo: LocalUndo,
    dirty: DirtySram,
}

pub(super) struct Window {
    span: Option<Span>,
    ordinary_at: Option<u64>,
    rollbacks: u32,
    #[cfg(feature = "jag-play-stats")]
    pub stats: super::RiscPlayStats,
}

impl Window {
    fn new() -> Self {
        Self {
            span: None,
            ordinary_at: None,
            rollbacks: 0,
            #[cfg(feature = "jag-play-stats")]
            stats: super::RiscPlayStats::default(),
        }
    }

    /// This span includes the requested system edge.
    pub fn covers(&self, at: u64) -> bool {
        self.span.as_ref().is_some_and(|span| at < span.end)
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
        if at == span.end {
            Self::mirror(cpu, ram, &span.dirty);
            self.ordinary_at = (span.stop != LocalStop::Deadline).then_some(at);
        } else {
            self.rollbacks = self.rollbacks.saturating_add(1);
            cpu.undo_local(span.undo);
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
        at: u64,
        target: u64,
        period: u64,
        host_busy: bool,
    ) -> u64 {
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
        let cap = match self.rollbacks {
            0..=3 => WINDOW_CLOCKS,
            4..=15 => 64,
            _ => 24,
        };
        let clocks = target.saturating_sub(at).div_ceil(period).min(cap);
        let start = cpu.now();
        let (run, undo) = cpu.run_local_reversible(start + clocks);
        #[cfg(feature = "jag-play-stats")]
        self.stats
            .record(&run, run.now - start, Some(undo.payload_bytes()));
        let end = deadline(at, run.now - start, period);
        if at == end {
            self.ordinary_at = Some(at);
        } else {
            self.span = Some(Span {
                start: at,
                end,
                stop: run.stop,
                undo,
                dirty: run.dirty,
            });
        }
        end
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
}

impl RiscWindows {
    pub fn new() -> Self {
        Self {
            gpu: Window::new(),
            dsp: Window::new(),
        }
    }

    pub fn prepare(&mut self, board: &mut Board, at: u64, target: u64, period: u64) -> u64 {
        let gpu = self.gpu.prepare(
            &mut board.gpu,
            &mut board.gpu_ram,
            at,
            target,
            period,
            board.gpu_host_busy,
        );
        let busy = board.jerry.host_busy();
        let dsp = self.dsp.prepare(
            &mut board.jerry.dsp,
            &mut board.jerry.ram,
            at,
            target,
            period,
            busy,
        );
        gpu.min(dsp)
    }

    pub fn sync(&mut self, board: &mut Board, variant: Variant, period: u64) {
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

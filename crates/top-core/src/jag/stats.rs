// SPDX-License-Identifier: MPL-2.0
//! Host-side diagnostics for the unobserved scheduler. These counters never
//! enter the scalar continuation or backing memory.

use top_jrisc::{LocalRun, LocalStop};

/// Diagnostics accumulated by one core's local windows.
#[derive(Debug, Default)]
pub struct RiscPlayStats {
    pub attempts: u64,
    pub windows: u64,
    pub ticks: u64,
    pub instructions: u64,
    /// Bucket zero is zero. Bucket 1 is one, bucket 2 is 2–3,
    /// and bucket 8 is 128 or more.
    pub tick_histogram: [u64; 9],
    /// Uses the same buckets as `tick_histogram`.
    pub instruction_histogram: [u64; 9],
    pub stops: [u64; 11],
    pub zero_stops: [u64; 11],
    pub gateway_sleep_ticks: u64,
    pub rollbacks: u64,
    pub replayed_ticks: u64,
    pub checkpoint_copies: u64,
    pub checkpoint_bytes: u64,
    pub journal_bytes: u64,
}

impl RiscPlayStats {
    pub const STOP_REASONS: [&str; 11] = [
        "deadline",
        "stopped",
        "single_step",
        "interrupt",
        "cpu_interrupt",
        "gateway",
        "device",
        "control_write",
        "matrix",
        "pipeline",
        "waiting_gateway",
    ];

    pub(super) fn record(
        &mut self,
        run: &LocalRun,
        ticks: u64,
        checkpoint: Option<(usize, usize)>,
    ) {
        if let Some((scalars, journal)) = checkpoint {
            self.checkpoint_copies += 1;
            self.checkpoint_bytes += scalars as u64;
            self.journal_bytes += journal as u64;
        }
        self.record_stop(run.stop, ticks == 0);
        if ticks != 0 {
            self.windows += 1;
            self.ticks += ticks;
            self.instructions += run.instructions;
            let bucket = |n: u64| (64 - n.leading_zeros()).min(8) as usize;
            self.tick_histogram[bucket(ticks)] += 1;
            self.instruction_histogram[bucket(run.instructions)] += 1;
        }
    }

    pub(super) fn record_stop(&mut self, reason: LocalStop, zero: bool) {
        self.attempts += 1;
        let stop = match reason {
            LocalStop::Deadline => 0,
            LocalStop::Stopped => 1,
            LocalStop::SingleStep => 2,
            LocalStop::Interrupt => 3,
            LocalStop::CpuInterrupt => 4,
            LocalStop::Gateway => 5,
            LocalStop::Device => 6,
            LocalStop::ControlWrite => 7,
            LocalStop::Matrix => 8,
            LocalStop::Pipeline => 9,
            LocalStop::WaitingGateway => 10,
        };
        self.stops[stop] += 1;
        self.zero_stops[stop] += u64::from(zero);
    }

    pub(super) fn accumulate(&mut self, pass: &Self) {
        self.attempts += pass.attempts;
        self.windows += pass.windows;
        self.ticks += pass.ticks;
        self.instructions += pass.instructions;
        self.rollbacks += pass.rollbacks;
        self.replayed_ticks += pass.replayed_ticks;
        self.checkpoint_copies += pass.checkpoint_copies;
        self.checkpoint_bytes += pass.checkpoint_bytes;
        self.journal_bytes += pass.journal_bytes;
        self.gateway_sleep_ticks += pass.gateway_sleep_ticks;
        for (sum, &value) in self.tick_histogram.iter_mut().zip(&pass.tick_histogram) {
            *sum += value;
        }
        for (sum, &value) in self
            .instruction_histogram
            .iter_mut()
            .zip(&pass.instruction_histogram)
        {
            *sum += value;
        }
        for (sum, &value) in self.stops.iter_mut().zip(&pass.stops) {
            *sum += value;
        }
        for (sum, &value) in self.zero_stops.iter_mut().zip(&pass.zero_stops) {
            *sum += value;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum PlayEdge {
    Reset,
    BusEffect,
    Refresh,
    BlitterSlot,
    Peripheral,
    Gpu,
    Dsp,
    HostCpu,
    Arbitration,
    Object,
    Raster,
    BoardLatch,
}

/// Cumulative host-side Play diagnostics since power-on.
#[derive(Debug, Default)]
pub struct PlayStats {
    pub system_edges: u64,
    pub non_system_edges: u64,
    pub skipped_system_edges: u64,
    /// One primary reason per visited system edge, in `EDGE_REASONS` order.
    pub edge_reasons: [u64; 12],
    pub gpu: RiscPlayStats,
    pub dsp: RiscPlayStats,
    /// One counter per master, in bus master order.
    pub grants: [u64; 6],
    pub blitter_slots: u64,
    pub chained_blitter_edges: u64,
    pub chained_risc_beats: u64,
    pub op_visits: u64,
    pub op_pixel_visits: u64,
    pub raster_visits: u64,
    pub raster_batches: u64,
}

impl PlayStats {
    pub const EDGE_REASONS: [&str; 12] = [
        "reset",
        "bus_effect",
        "refresh",
        "blitter_slot",
        "peripheral",
        "gpu",
        "dsp",
        "host_cpu",
        "arbitration",
        "object",
        "raster",
        "board_latch",
    ];

    pub(super) fn edge(&mut self, reason: PlayEdge) {
        self.system_edges += 1;
        self.edge_reasons[reason as usize] += 1;
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Retained V810 timing measurements and a snapshot of the current cut.

use alloc::vec::Vec;

pub use top_bus::PcfxBusRegion;

use crate::Time;

/// Elapsed time in PC-FX reference ticks. Zero-duration observations are included.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PcfxElapsed {
    pub count: u64,
    pub total_ticks: u64,
    pub max_ticks: u64,
}

/// A CPU beat granted by the board, still visible at the current cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxBusReceipt {
    pub address: u32,
    pub grant: Time,
    /// Scheduled edge for a pending beat, actual edge for an applied beat.
    pub effect: Time,
    pub applied: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PcfxTimingView {
    pub through: Option<Time>,
    /// Completed CPU beats by decoded target, measured from grant to actual application.
    pub waits: Vec<(PcfxBusRegion, PcfxElapsed)>,
    /// Completed deliveries by V810 level, from presentation on the CPU pin to
    /// first acceptance. Includes time spent masked by the CPU.
    pub irq_latency: Vec<(u8, PcfxElapsed)>,
    /// Beats applied without their grant or IRQs accepted without a matching
    /// observed presentation. The missing duration is excluded from totals.
    pub bus_gaps: u64,
    pub irq_gaps: u64,
    /// Timeline replacements since the collector was enabled or cleared.
    pub timeline_gaps: u64,
    pub cache_valid_entries: u16,
    pub cache_valid_subblocks: u16,
    pub cache_enabled: bool,
    /// Refill tag replacements that displaced at least one valid sub-block.
    pub cache_evictions: u64,
    pub cache_evicted_subblocks: u64,
    pub receipt: Option<PcfxBusReceipt>,
}

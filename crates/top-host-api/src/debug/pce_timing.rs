// SPDX-License-Identifier: MPL-2.0
//! Retained PC Engine bus and IRQ timing data.

use alloc::vec::Vec;

pub use top_bus::pce_observe::{AccessRole as PceAccessRole, Address as PceAddress};
use top_time::Time;

use super::PceBankAddress;

/// Reference-grid ticks per PC Engine master clock.
pub const PCE_MASTER_CLOCK_TICKS: u64 = top_time::PceTimebase::MASTER;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceVideoWait {
    pub seq: u32,
    pub address: PceAddress,
    pub role: PceAccessRole,
    pub write: bool,
    pub request: Time,
    pub strobe: Time,
    pub end: Time,
    pub fixed_master_clocks: u8,
    pub contention_master_clocks: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceInstructionTiming {
    pub pc: u16,
    pub bank: PceBankAddress,
    pub opcode: u8,
    pub start: Time,
    pub end: Time,
    pub start_cycle_master_clocks: u8,
    pub block_reads: u32,
    pub block_writes: u32,
    pub video_wait_master_clocks: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceIrqSource {
    Irq2,
    Irq1,
    Timer,
    Nmi,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceIrqLatency {
    pub source: PceIrqSource,
    /// Absent if the assertion preceded the observed interval.
    pub asserted: Option<Time>,
    /// First eligible sample for this assertion and service. NMI is edge
    /// latched and has no maskable IRQ sample.
    pub eligible: Option<Time>,
    pub accepted: Option<Time>,
    pub handler: Time,
    pub vector: u16,
    pub pc: u16,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PceTimingView {
    pub recording: bool,
    /// Discontinuities (reset, restore, or disabled interval) and incomplete
    /// correlations at the front of a capture. Evictions are counted separately.
    pub gaps: u64,
    pub wait_evictions: u64,
    pub instruction_evictions: u64,
    pub irq_evictions: u64,
    pub waits: Vec<PceVideoWait>,
    pub instructions: Vec<PceInstructionTiming>,
    pub irqs: Vec<PceIrqLatency>,
}

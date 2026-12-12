// SPDX-License-Identifier: MPL-2.0
//! Placeholder timing tables.
//!
//! Nothing in this file is a hardware measurement. The dividers are the design
//! inputs to the prototype so the
//! two timebases have a shared nominal ratio to disagree about. SDRAM beat
//! lengths are the figures that review says belong in an arbiter table; this
//! prototype does not establish them. Refresh, DMA, and bus-cycle lengths are
//! pure placeholders.

/// SH-2 clock in Fable ticks. Design input from Fable §2.3 (`[lead]` there).
pub const SH2_CLOCK_TICKS: u64 = 7;
/// 68000 clock in Fable ticks. Design input from Fable §2.3.
pub const M68K_CLOCK_TICKS: u64 = 21;
/// Z80 clock in Fable ticks. Design input from Fable §2.3.
pub const Z80_CLOCK_TICKS: u64 = 45;

/// Sub-CPU cycle / Fable tick = 567/44.
///
/// Nominal model only: NTSC MCLK = 15 × (315/88) MHz, tick = 1/(3×MCLK),
/// sub-CPU = 50 MHz / 4 = 12.5 MHz. Arithmetic:
/// `3 × (4725/88e6) / 12.5e6 = 567/44`. Not a measured crystal ratio.
pub const SUB_CYCLE_NUM: u64 = 567;
pub const SUB_CYCLE_DEN: u64 = 44;

/// 3 × MCLK in Hz, as `num/den`. MCLK = 590_625_000/11 Hz.
pub const TICKS_PER_SECOND_NUM: u128 = 1_771_875_000;
pub const TICKS_PER_SECOND_DEN: u128 = 11;

/// PLACEHOLDER. Fable §2.1 says the 68000 starts a bus cycle about every four clocks.
pub const M68K_BUS_CLOCKS: u16 = 4;
/// PLACEHOLDER Z80 internal machine cycle.
pub const Z80_INTERNAL_CLOCKS: u16 = 4;
/// PLACEHOLDER Z80 banked 68000-bus access, longer than an internal cycle.
pub const Z80_BANKED_CLOCKS: u16 = 8;
/// PLACEHOLDER cache-hit cost. The deep-dive notes one hit cycle; not re-proven here.
pub const SH2_HIT_CLOCKS: u16 = 1;
/// Table input cited by Fable §2.4 (12 clocks per eight-word read, also used
/// here for a one-word miss / cache-through). Not established by this crate.
pub const SH2_READ_CLOCKS: u16 = 12;
/// Table input cited alongside the 12-clock read (2-clock write). Not established here.
pub const SH2_WRITE_CLOCKS: u16 = 2;
/// PLACEHOLDER sub-CPU local or Word-RAM beat, in sub-CPU cycles.
pub const SUB_BUS_CLOCKS: u16 = 4;
/// PLACEHOLDER instruction-boundary line sample, one clock of that CPU.
pub const SAMPLE_CLOCKS: u16 = 1;
/// PLACEHOLDER VDP-DMA beat, in 68000 clocks.
pub const DMA_BEAT_CLOCKS: u16 = 2;

/// PLACEHOLDER DRAM refresh. A cycle whose tick interval crosses `PERIOD`
/// stretches by `STALL`. Both are multiples of a 68000 clock so that CPU stays
/// on its grid. Not a refresh pattern from a spec.
pub const REFRESH_PERIOD_TICKS: u64 = 512 * M68K_CLOCK_TICKS;
pub const REFRESH_STALL_TICKS: u64 = 3 * M68K_CLOCK_TICKS;

/// PLACEHOLDER spacing of VDP input edges. Fable §2.3 lists one scanline as
/// 10_260 ticks; used only so the lazy device has a published edge.
pub const SCANLINE_TICKS: u64 = 10_260;

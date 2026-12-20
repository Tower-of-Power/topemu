// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx event viewer and frame-budget data (`#424`): a line × time grid
//! of bus ownership (`CPU`, `Suzy`, `LCD DMA`, `DRAM refresh`), `CPUSLEEP`,
//! per-timer / `ComLynx` UART IRQs, and `Mikey` / `Suzy` / `MAPCTL` register
//! accesses, paired with exact 16 MHz master-tick frame budget accounting.
//!
//! # Overview
//!
//! Opt-in observation only: nothing is recorded until
//! [`super::Probe::set_lynx_events`] enables capture, and turning capture off
//! restores the zero-overhead `Play` path. Records are host-side debug metadata
//! — never serialized in savestates, never part of canonical `VID2`/`AUD1`
//! digests or machine identity.

use alloc::vec::Vec;

use crate::Time;

/// Nominal 60 Hz Atari Lynx line duration in 16 MHz master ticks (`159 * 16`).
pub const LYNX_NOMINAL_LINE_TICKS: u32 = 2_544;
/// Nominal 60 Hz Atari Lynx lines per frame (`3` `VBlank` + `102` visible).
pub const LYNX_NOMINAL_FRAME_LINES: u16 = 105;
/// Nominal 60 Hz Atari Lynx frame duration in 16 MHz master ticks (`105 * 2,544`).
pub const LYNX_NOMINAL_FRAME_TICKS: u64 = 267_120;
/// Bus occupation in 16 MHz master ticks for one 8-byte `LCD DMA` burst.
pub const LYNX_LCD_DMA_BURST_TICKS: u16 = 28;
/// Bus occupation in 16 MHz master ticks for one standalone `DRAM` refresh.
pub const LYNX_DRAM_REFRESH_TICKS: u16 = 4;
/// Hard per-frame record cap for retained events.
pub const MAX_LYNX_FRAME_EVENTS: usize = 32_768;
/// Maximum number of finalized frames retained alongside the open partial frame.
pub const MAX_LYNX_EVENT_FRAMES: usize = 2;
/// Maximum coalesced bus-ownership spans retained per scanline.
pub const MAX_LYNX_LINE_SPANS: usize = 512;

/// Primary owner of the shared 64 KiB `DRAM` / system bus on a 16 MHz master tick.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum LynxBusOwner {
    /// 65SC02 CPU executing a granted bus cycle.
    Cpu,
    /// `Suzy` sprite engine executing on the bus while the 65SC02 sleeps.
    Suzy,
    /// `Mikey` 28-tick 8-byte `LCD DMA` burst.
    LcdDma,
    /// `Mikey` 4-tick standalone `DRAM` refresh.
    Refresh,
    /// Powered off or ungranted idle tick.
    #[default]
    Idle,
}

impl LynxBusOwner {
    /// All bus-owner variants in legend / display order.
    pub const ALL: [Self; 5] = [
        Self::Cpu,
        Self::Suzy,
        Self::LcdDma,
        Self::Refresh,
        Self::Idle,
    ];

    /// Zero-based slot index matching [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Cpu => 0,
            Self::Suzy => 1,
            Self::LcdDma => 2,
            Self::Refresh => 3,
            Self::Idle => 4,
        }
    }

    /// Human-readable label for legends, tooltips, and budget tables.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU (65SC02)",
            Self::Suzy => "Suzy",
            Self::LcdDma => "LCD DMA",
            Self::Refresh => "DRAM refresh",
            Self::Idle => "Idle",
        }
    }
}

/// Filter categories for the Atari Lynx event viewer.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LynxEventCategory {
    /// `Suzy` sprite runs, 28-tick `LCD DMA` bursts, and 4-tick `DRAM` refreshes.
    BusOwnership,
    /// `CPUSLEEP` entry and wake (`Suzy` completion or `Mikey` IRQ).
    CpuSleep,
    /// Per-timer (`T0`–`T3`, `T5`–`T7`) and `ComLynx` UART (bit 4) IRQs.
    TimerIrq,
    /// `Mikey` (`$FD00–$FDFF`) and `MAPCTL` (`$FFF9`) register accesses.
    MikeyAccess,
    /// `Suzy` (`$FC00–$FCFF`) register accesses.
    SuzyAccess,
}

impl LynxEventCategory {
    /// All categories in UI filter order.
    pub const ALL: [Self; 5] = [
        Self::BusOwnership,
        Self::CpuSleep,
        Self::TimerIrq,
        Self::MikeyAccess,
        Self::SuzyAccess,
    ];

    /// Zero-based slot index matching [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::BusOwnership => 0,
            Self::CpuSleep => 1,
            Self::TimerIrq => 2,
            Self::MikeyAccess => 3,
            Self::SuzyAccess => 4,
        }
    }

    /// Human-readable label for the filter bar and detail card.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BusOwnership => "Bus / Suzy / DMA",
            Self::CpuSleep => "CPU sleep",
            Self::TimerIrq => "Timer / UART IRQ",
            Self::MikeyAccess => "Mikey / MAPCTL",
            Self::SuzyAccess => "Suzy reg",
        }
    }
}

/// Bit flags for `Mikey` interrupt sources (`INTSET`/`INTRST`, `$FD80–$FD81`).
pub mod lynx_irq_source {
    /// Timer 0 (`HBlank` / horizontal line).
    pub const TIMER0: u8 = 1 << 0;
    /// Timer 1.
    pub const TIMER1: u8 = 1 << 1;
    /// Timer 2 (`VBlank` / vertical frame).
    pub const TIMER2: u8 = 1 << 2;
    /// Timer 3.
    pub const TIMER3: u8 = 1 << 3;
    /// `ComLynx` UART (bit 4; Timer 4 has no timer IRQ).
    pub const UART: u8 = 1 << 4;
    /// Timer 5.
    pub const TIMER5: u8 = 1 << 5;
    /// Timer 6.
    pub const TIMER6: u8 = 1 << 6;
    /// Timer 7.
    pub const TIMER7: u8 = 1 << 7;
}

/// Names of the interrupt source bits set in a [`lynx_irq_source`] bitmask.
#[must_use]
pub fn lynx_irq_source_names(mask: u8) -> Vec<&'static str> {
    let mut out = Vec::new();
    for (bit, name) in [
        (lynx_irq_source::TIMER0, "T0 (HBlank)"),
        (lynx_irq_source::TIMER1, "T1"),
        (lynx_irq_source::TIMER2, "T2 (VBlank)"),
        (lynx_irq_source::TIMER3, "T3"),
        (lynx_irq_source::UART, "UART"),
        (lynx_irq_source::TIMER5, "T5"),
        (lynx_irq_source::TIMER6, "T6"),
        (lynx_irq_source::TIMER7, "T7"),
    ] {
        if (mask & bit) != 0 {
            out.push(name);
        }
    }
    out
}

/// Why a `CPUSLEEP` interval ended (or remained open at the cut).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxSleepWakeReason {
    /// `Suzy` finished its SCB list and set `suzy_done_pending`.
    SuzyDone,
    /// An enabled `Mikey` IRQ (`pending & mask != 0`) woke the CPU mid-sprite.
    Irq { pending: u8 },
    /// Still sleeping at the end of this frame or stop cut.
    Open,
}

impl LynxSleepWakeReason {
    /// Short human-readable label for summaries.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SuzyDone => "Suzy done",
            Self::Irq { .. } => "IRQ wake",
            Self::Open => "open",
        }
    }
}

/// What happened at a grid event on the Atari Lynx timeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxEventKind {
    /// CPU read or write to `Mikey` (`$FD00–$FDFF`), `Suzy` (`$FC00–$FCFF`), or `MAPCTL` (`$FFF9`).
    RegisterAccess {
        address: u16,
        value: u8,
        write: bool,
        wait_ticks: u16,
        duration_ticks: u16,
    },
    /// One 28-tick 8-byte `LCD DMA` burst in Phase 5.
    LcdDma {
        dma_addr: u16,
        duration_ticks: u16,
        during_sleep: bool,
    },
    /// One 4-tick standalone `DRAM` refresh in Phase 5 (`VBlank` or `DISPCTL.0 = 0`).
    DramRefresh {
        duration_ticks: u16,
        during_sleep: bool,
    },
    /// One `Suzy` sprite execution span while the CPU slept.
    SuzyRun {
        scb: u16,
        sprsys: u8,
        duration_ticks: u32,
        lcd_dma_ticks: u32,
        handshake_ticks: u32,
        completed: bool,
    },
    /// One `CPUSLEEP` interval (`$FD91` write `$00` through `Suzy` completion or IRQ wake).
    CpuSleep {
        scb: u16,
        duration_ticks: u32,
        wake: LynxSleepWakeReason,
    },
    /// Per-timer (`T0`–`T3`, `T5`–`T7`) or `ComLynx` UART (bit 4) IRQ latch/wake edge.
    TimerIrq {
        /// Bitmask of [`lynx_irq_source`] bits triggered on this tick.
        sources: u8,
        /// Effective `Mikey` IRQ enable mask (`timer_mask | (uart_en << 4)`).
        enabled_mask: u8,
        /// Subset of `sources` that transitioned `0 -> 1` in `INTSET`.
        newly_latched: u8,
        /// Full `INTSET` pending register after this event.
        pending: u8,
        /// True when triggered by a CPU `TIMnCTLB` strobe or `INTSET` write.
        software: bool,
        /// True when this IRQ woke a sleeping CPU in Phase 6.
        woke_cpu: bool,
    },
}

impl LynxEventKind {
    /// Filter category of this event.
    #[must_use]
    pub const fn category(self) -> LynxEventCategory {
        match self {
            Self::RegisterAccess { address, .. } => {
                if address >= 0xfc00 && address <= 0xfcff {
                    LynxEventCategory::SuzyAccess
                } else {
                    LynxEventCategory::MikeyAccess
                }
            }
            Self::LcdDma { .. } | Self::DramRefresh { .. } | Self::SuzyRun { .. } => {
                LynxEventCategory::BusOwnership
            }
            Self::CpuSleep { .. } => LynxEventCategory::CpuSleep,
            Self::TimerIrq { .. } => LynxEventCategory::TimerIrq,
        }
    }

    /// Associated hardware register address, when applicable.
    #[must_use]
    pub const fn register_address(self) -> Option<u16> {
        match self {
            Self::RegisterAccess { address, .. } => Some(address),
            Self::LcdDma { .. } => Some(0xfd92),
            Self::DramRefresh { .. } => None,
            Self::SuzyRun { .. } => Some(0xfc91),
            Self::CpuSleep { .. } => Some(0xfd91),
            Self::TimerIrq { .. } => Some(0xfd81),
        }
    }

    /// Canonical hardware register name, when applicable.
    #[must_use]
    pub const fn register_name(self) -> Option<&'static str> {
        match self.register_address() {
            Some(addr) => lynx_io_register_name(addr),
            None => None,
        }
    }

    /// Horizontal span in 16 MHz master ticks for grid rendering (`1` for point events).
    #[must_use]
    pub const fn span_ticks(self) -> u32 {
        match self {
            Self::LcdDma { duration_ticks, .. } | Self::DramRefresh { duration_ticks, .. } => {
                if duration_ticks == 0 {
                    1
                } else {
                    duration_ticks as u32
                }
            }
            Self::SuzyRun { duration_ticks, .. } | Self::CpuSleep { duration_ticks, .. } => {
                if duration_ticks == 0 {
                    1
                } else {
                    duration_ticks
                }
            }
            Self::RegisterAccess { .. } | Self::TimerIrq { .. } => 1,
        }
    }
}

/// One captured event positioned on the Atari Lynx line × time grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxFrameEvent {
    /// Monotonic sequence number within the capture epoch.
    pub seq: u64,
    /// Absolute `DomainId::Lynx` 16 MHz master tick of the event (start tick for spans).
    pub tick: u64,
    /// Zero-based sequential line index within the captured frame (`0..lines.len()`).
    pub line: u16,
    /// Master tick offset from the start of `line`.
    pub line_tick: u32,
    /// `Mikey` `lcd.raster()` value (`0..=101` on visible lines).
    pub raster: u8,
    /// True on visible scanlines, false during `VBlank`.
    pub visible: bool,
    /// Issuing or active 65SC02 instruction PC (`$0000–$FFFF`) for listing/source navigation.
    pub pc: u16,
    pub kind: LynxEventKind,
}

impl LynxFrameEvent {
    /// Associated hardware register name, when applicable.
    #[must_use]
    pub const fn register(&self) -> Option<&'static str> {
        self.kind.register_name()
    }

    /// Associated hardware register address, when applicable.
    #[must_use]
    pub const fn register_address(&self) -> Option<u16> {
        self.kind.register_address()
    }

    /// 32-bit PC address suitable for [`super::Probe::listing`], [`super::Probe::symbol_at`],
    /// and [`super::Probe::source_view`] navigation hooks.
    #[must_use]
    pub fn pc_address(&self) -> u32 {
        u32::from(self.pc)
    }
}

/// One contiguous bus-ownership and CPU-sleep segment within a scanline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxBusSpan {
    /// Inclusive master-tick offset from the start of the line.
    pub start_tick: u32,
    /// Length of this contiguous span in 16 MHz master ticks.
    pub duration_ticks: u32,
    /// Bus master during this span.
    pub owner: LynxBusOwner,
    /// True while `Mikey` `CPUSLEEP` held the 65SC02 asleep during this span.
    pub cpu_sleeping: bool,
}

/// Per-line bus-ownership breakdown and coalesced span timeline for one Lynx scanline.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LynxLineTimeline {
    /// Zero-based sequential line index within the captured frame.
    pub line: u16,
    /// `Mikey` `lcd.raster()` (`0..=101` on visible lines).
    pub raster: u8,
    /// True on visible lines, false during `VBlank`.
    pub visible: bool,
    /// Absolute 16 MHz master tick where this scanline started.
    pub start_tick: u64,
    /// Total 16 MHz master ticks elapsed on this scanline.
    pub duration_ticks: u32,
    /// Configured Timer 0 line period in master ticks (`2,544` at standard 60 Hz).
    pub expected_ticks: u32,
    /// True once the line closed at the next Timer 0 borrow; false while still open.
    pub complete: bool,
    /// Ticks on this line owned by the 65SC02 CPU.
    pub cpu_ticks: u32,
    /// Ticks on this line owned by `Suzy` (sprite work + DMA handshake).
    pub suzy_ticks: u32,
    /// Ticks on this line owned by `Mikey` `LCD DMA` bursts.
    pub lcd_dma_ticks: u32,
    /// Ticks on this line owned by standalone `DRAM` refresh.
    pub refresh_ticks: u32,
    /// Ticks on this line with no active bus master.
    pub idle_ticks: u32,
    /// Ticks on this line where `CPUSLEEP` held the 65SC02 asleep.
    pub cpu_sleep_ticks: u32,
    /// Coalesced contiguous bus-ownership spans across `[0, duration_ticks)`.
    pub spans: Vec<LynxBusSpan>,
}

impl LynxLineTimeline {
    /// Look up the bus owner and sleep flag covering `line_tick`.
    #[must_use]
    pub fn state_at(&self, line_tick: u32) -> Option<(LynxBusOwner, bool)> {
        self.spans
            .iter()
            .find(|span| {
                line_tick >= span.start_tick
                    && line_tick < span.start_tick.saturating_add(span.duration_ticks)
            })
            .map(|span| (span.owner, span.cpu_sleeping))
    }
}

/// Master-tick (16 MHz) frame budget accounting for one Atari Lynx frame (`#424`).
///
/// Bus-ownership buckets partition `total_ticks` exactly:
/// `cpu_ticks + suzy_ticks + lcd_dma_ticks + refresh_ticks + idle_ticks == total_ticks`.
///
/// CPU sleep is accounted orthogonally because `Suzy` runs while the 65SC02 sleeps
/// (`CPUSLEEP`) and `LCD DMA` can stall either an awake CPU (`cpu_stalled_ticks`)
/// or a sleeping `Suzy` (`suzy_lcd_dma_ticks`):
/// `cpu_sleep_ticks + cpu_awake_ticks == total_ticks`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LynxFrameBudget {
    /// Total 16 MHz master ticks elapsed in this frame interval.
    pub total_ticks: u64,
    /// Master ticks owned by the 65SC02 CPU (sum of granted bus cycle durations).
    pub cpu_ticks: u64,
    /// Master ticks owned by `Suzy` (active sprite work plus DMA grant handshake overhead).
    pub suzy_ticks: u64,
    /// Subset of `suzy_ticks` spent on `Suzy` `LCD DMA` release/re-acquire handshake overhead.
    pub suzy_dma_handshake_ticks: u64,
    /// Master ticks owned by `Mikey` 28-tick `LCD DMA` bursts (awake CPU stalls + `Suzy` stalls).
    pub lcd_dma_ticks: u64,
    /// Master ticks owned by `Mikey` 4-tick standalone `DRAM` refreshes.
    pub refresh_ticks: u64,
    /// Master ticks with no active bus master (powered off or idle).
    pub idle_ticks: u64,
    /// Total master ticks with `Mikey` `CPUSLEEP` active.
    pub cpu_sleep_ticks: u64,
    /// Total master ticks with the 65SC02 awake (`total_ticks - cpu_sleep_ticks`).
    pub cpu_awake_ticks: u64,
    /// Awake CPU ticks stalled waiting on `LCD DMA` or `DRAM` refresh (`at < bus_until`).
    pub cpu_stalled_ticks: u64,
    /// Sleeping ticks where `LCD DMA` owned the bus while `Suzy` yielded.
    pub suzy_lcd_dma_ticks: u64,
    /// Count of 28-tick `LCD DMA` bursts observed in this frame.
    pub lcd_dma_bursts: u32,
    /// Count of 4-tick standalone `DRAM` refreshes observed in this frame.
    pub refresh_count: u32,
    /// Count of `CPUSLEEP` intervals started or active in this frame.
    pub sleep_intervals: u32,
    /// Per-IRQ-bit trigger counts (`0..=3, 5..=7`: Timers 0..3, 5..7; `4`: `ComLynx` UART).
    pub irq_counts: [u32; 8],
}

impl LynxFrameBudget {
    /// Sum of the five mutually exclusive bus-ownership buckets.
    #[must_use]
    pub const fn bus_total(&self) -> u64 {
        self.cpu_ticks
            .saturating_add(self.suzy_ticks)
            .saturating_add(self.lcd_dma_ticks)
            .saturating_add(self.refresh_ticks)
            .saturating_add(self.idle_ticks)
    }

    /// True when both the bus-ownership and sleep/awake partitions equal `total_ticks`.
    #[must_use]
    pub const fn is_balanced(&self) -> bool {
        self.bus_total() == self.total_ticks
            && self.cpu_sleep_ticks.saturating_add(self.cpu_awake_ticks) == self.total_ticks
    }

    /// Pure `Suzy` sprite work ticks excluding DMA handshake overhead.
    #[must_use]
    pub const fn suzy_work_ticks(&self) -> u64 {
        self.suzy_ticks
            .saturating_sub(self.suzy_dma_handshake_ticks)
    }

    /// Share of `part` within `total_ticks` in basis points (`0..=10_000`, i.e. `0.00%..=100.00%`).
    #[must_use]
    pub fn basis_points(&self, part: u64) -> u16 {
        share_basis_points(part, self.total_ticks)
    }
}

/// Integer percentage share in basis points (`0..=10_000`, where `10_000 == 100.00%`),
/// rounded to nearest using pure integer arithmetic (zero floats).
#[must_use]
pub fn share_basis_points(part: u64, total: u64) -> u16 {
    if total == 0 {
        return 0;
    }
    let num = u128::from(part) * 10_000 + u128::from(total) / 2;
    let scaled = (num / u128::from(total)).min(10_000);
    u16::try_from(scaled).unwrap_or(10_000)
}

/// Owned event, bus-ownership, and frame-budget capture for one finalized or open Lynx frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxEventFrame {
    /// Logical field/frame sequence index once finalized, or `None` while open.
    pub frame_index: Option<u64>,
    /// Inclusive start cut of this retained frame interval.
    pub start: Time,
    /// Exclusive end cut of this retained frame interval.
    pub end: Time,
    /// True when capture observed the entire logical frame without gaps.
    pub complete: bool,
    /// Exact 16 MHz master-tick budget for `[start, end)`.
    pub budget: LynxFrameBudget,
    /// Captured events in tick order (stable in observation order at ties).
    pub events: Vec<LynxFrameEvent>,
    /// Per-line bus-ownership timelines in chronological order.
    pub lines: Vec<LynxLineTimeline>,
    /// Events dropped because [`MAX_LYNX_FRAME_EVENTS`] was reached.
    pub lost: u64,
}

impl LynxEventFrame {
    /// Look up the recorded timeline for sequential line index `line`.
    #[must_use]
    pub fn line_timeline(&self, line: u16) -> Option<&LynxLineTimeline> {
        self.lines.iter().find(|row| row.line == line)
    }

    /// Widest line duration in ticks observed in this frame (falls back to nominal 60 Hz).
    #[must_use]
    pub fn max_line_ticks(&self) -> u32 {
        self.lines
            .iter()
            .map(|row| row.duration_ticks.max(row.expected_ticks))
            .max()
            .filter(|&ticks| ticks > 0)
            .unwrap_or(LYNX_NOMINAL_LINE_TICKS)
    }
}

/// Owned snapshot of the Atari Lynx event viewer and frame budget capture.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxEventsView {
    /// Increments on clear, savestate load, rewind, detach, or disable/re-enable.
    pub epoch: u64,
    /// Machine cut at snapshot time.
    pub cut: Time,
    /// Up to [`MAX_LYNX_EVENT_FRAMES`] finalized frames (oldest first) plus one open frame.
    pub frames: Vec<LynxEventFrame>,
    /// Finalized frames evicted by the bounded frame-history limit.
    pub evicted_frames: u64,
    /// Forward observation gaps (unobserved execution between captured passes).
    pub gaps: u64,
}

/// Canonical Atari Lynx hardware register name for `Suzy` (`$FC00–$FCFF`),
/// `Mikey` (`$FD00–$FDFF`), and `MAPCTL` (`$FFF9`).
#[must_use]
#[allow(clippy::too_many_lines)] // Complete Mikey + Suzy register table.
pub const fn lynx_io_register_name(address: u16) -> Option<&'static str> {
    match address {
        // Suzy ($FC00–$FCB3)
        0xfc00 => Some("TMPADRL"),
        0xfc01 => Some("TMPADRH"),
        0xfc02 => Some("TILTACUML"),
        0xfc03 => Some("TILTACUMH"),
        0xfc04 => Some("HOFFL"),
        0xfc05 => Some("HOFFH"),
        0xfc06 => Some("VOFFL"),
        0xfc07 => Some("VOFFH"),
        0xfc08 => Some("VIDBASL"),
        0xfc09 => Some("VIDBASH"),
        0xfc0a => Some("COLLBASL"),
        0xfc0b => Some("COLLBASH"),
        0xfc0c => Some("VIDADRL"),
        0xfc0d => Some("VIDADRH"),
        0xfc0e => Some("COLLADRL"),
        0xfc0f => Some("COLLADRH"),
        0xfc10 => Some("SCBNEXTL"),
        0xfc11 => Some("SCBNEXTH"),
        0xfc12 => Some("SPRDLINEL"),
        0xfc13 => Some("SPRDLINEH"),
        0xfc14 => Some("HPOSSTRTL"),
        0xfc15 => Some("HPOSSTRTH"),
        0xfc16 => Some("VPOSSTRTL"),
        0xfc17 => Some("VPOSSTRTH"),
        0xfc18 => Some("SPRHSIZL"),
        0xfc19 => Some("SPRHSIZH"),
        0xfc1a => Some("SPRVSIZL"),
        0xfc1b => Some("SPRVSIZH"),
        0xfc1c => Some("STRETCHL"),
        0xfc1d => Some("STRETCHH"),
        0xfc1e => Some("TILTL"),
        0xfc1f => Some("TILTH"),
        0xfc20 => Some("SPRDOFFL"),
        0xfc21 => Some("SPRDOFFH"),
        0xfc22 => Some("SPRVPOSL"),
        0xfc23 => Some("SPRVPOSH"),
        0xfc24 => Some("COLLOFFL"),
        0xfc25 => Some("COLLOFFH"),
        0xfc26 => Some("VSIZACUML"),
        0xfc27 => Some("VSIZACUMH"),
        0xfc28 => Some("HSIZOFFL"),
        0xfc29 => Some("HSIZOFFH"),
        0xfc2a => Some("VSIZOFFL"),
        0xfc2b => Some("VSIZOFFH"),
        0xfc2c => Some("SCBADRL"),
        0xfc2d => Some("SCBADRH"),
        0xfc2e => Some("PROCADRL"),
        0xfc2f => Some("PROCADRH"),
        0xfc52 => Some("MATHD"),
        0xfc53 => Some("MATHC"),
        0xfc54 => Some("MATHB"),
        0xfc55 => Some("MATHA"),
        0xfc56 => Some("MATHP"),
        0xfc57 => Some("MATHN"),
        0xfc60 => Some("MATHH"),
        0xfc61 => Some("MATHG"),
        0xfc62 => Some("MATHF"),
        0xfc63 => Some("MATHE"),
        0xfc6c => Some("MATHM"),
        0xfc6d => Some("MATHL"),
        0xfc6e => Some("MATHK"),
        0xfc6f => Some("MATHJ"),
        0xfc80 => Some("SPRCTL0"),
        0xfc81 => Some("SPRCTL1"),
        0xfc82 => Some("SPRCOLL"),
        0xfc83 => Some("SPRINIT"),
        0xfc88 => Some("SUZYHREV"),
        0xfc89 => Some("SUZYSREV"),
        0xfc90 => Some("SUZYBUSEN"),
        0xfc91 => Some("SPRGO"),
        0xfc92 => Some("SPRSYS"),
        0xfcb0 => Some("JOYSTICK"),
        0xfcb1 => Some("SWITCHES"),
        0xfcb2 => Some("RCART0"),
        0xfcb3 => Some("RCART1"),
        // Mikey timers ($FD00–$FD1F)
        0xfd00 => Some("TIM0BKUP"),
        0xfd01 => Some("TIM0CTLA"),
        0xfd02 => Some("TIM0CNT"),
        0xfd03 => Some("TIM0CTLB"),
        0xfd04 => Some("TIM1BKUP"),
        0xfd05 => Some("TIM1CTLA"),
        0xfd06 => Some("TIM1CNT"),
        0xfd07 => Some("TIM1CTLB"),
        0xfd08 => Some("TIM2BKUP"),
        0xfd09 => Some("TIM2CTLA"),
        0xfd0a => Some("TIM2CNT"),
        0xfd0b => Some("TIM2CTLB"),
        0xfd0c => Some("TIM3BKUP"),
        0xfd0d => Some("TIM3CTLA"),
        0xfd0e => Some("TIM3CNT"),
        0xfd0f => Some("TIM3CTLB"),
        0xfd10 => Some("TIM4BKUP"),
        0xfd11 => Some("TIM4CTLA"),
        0xfd12 => Some("TIM4CNT"),
        0xfd13 => Some("TIM4CTLB"),
        0xfd14 => Some("TIM5BKUP"),
        0xfd15 => Some("TIM5CTLA"),
        0xfd16 => Some("TIM5CNT"),
        0xfd17 => Some("TIM5CTLB"),
        0xfd18 => Some("TIM6BKUP"),
        0xfd19 => Some("TIM6CTLA"),
        0xfd1a => Some("TIM6CNT"),
        0xfd1b => Some("TIM6CTLB"),
        0xfd1c => Some("TIM7BKUP"),
        0xfd1d => Some("TIM7CTLA"),
        0xfd1e => Some("TIM7CNT"),
        0xfd1f => Some("TIM7CTLB"),
        // Mikey audio ($FD20–$FD50)
        0xfd20 => Some("AUD0VOL"),
        0xfd21 => Some("AUD0SHFTFB"),
        0xfd22 => Some("AUD0OUTVAL"),
        0xfd23 => Some("AUD0L8SHFT"),
        0xfd24 => Some("AUD0TBACK"),
        0xfd25 => Some("AUD0CTL"),
        0xfd26 => Some("AUD0COUNT"),
        0xfd27 => Some("AUD0MISC"),
        0xfd28 => Some("AUD1VOL"),
        0xfd29 => Some("AUD1SHFTFB"),
        0xfd2a => Some("AUD1OUTVAL"),
        0xfd2b => Some("AUD1L8SHFT"),
        0xfd2c => Some("AUD1TBACK"),
        0xfd2d => Some("AUD1CTL"),
        0xfd2e => Some("AUD1COUNT"),
        0xfd2f => Some("AUD1MISC"),
        0xfd30 => Some("AUD2VOL"),
        0xfd31 => Some("AUD2SHFTFB"),
        0xfd32 => Some("AUD2OUTVAL"),
        0xfd33 => Some("AUD2L8SHFT"),
        0xfd34 => Some("AUD2TBACK"),
        0xfd35 => Some("AUD2CTL"),
        0xfd36 => Some("AUD2COUNT"),
        0xfd37 => Some("AUD2MISC"),
        0xfd38 => Some("AUD3VOL"),
        0xfd39 => Some("AUD3SHFTFB"),
        0xfd3a => Some("AUD3OUTVAL"),
        0xfd3b => Some("AUD3L8SHFT"),
        0xfd3c => Some("AUD3TBACK"),
        0xfd3d => Some("AUD3CTL"),
        0xfd3e => Some("AUD3COUNT"),
        0xfd3f => Some("AUD3MISC"),
        0xfd40 => Some("ATTEN_A"),
        0xfd41 => Some("ATTEN_B"),
        0xfd42 => Some("ATTEN_C"),
        0xfd43 => Some("ATTEN_D"),
        0xfd44 => Some("MPAN"),
        0xfd50 => Some("MSTEREO"),
        // Mikey IRQ / system / GPIO / UART / display ($FD80–$FDBF)
        0xfd80 => Some("INTRST"),
        0xfd81 => Some("INTSET"),
        0xfd84 => Some("MAGRDY0"),
        0xfd85 => Some("MAGRDY1"),
        0xfd86 => Some("AUDIN"),
        0xfd87 => Some("SYSCTL1"),
        0xfd88 => Some("MIKEYHREV"),
        0xfd89 => Some("MIKEYSREV"),
        0xfd8a => Some("IODIR"),
        0xfd8b => Some("IODAT"),
        0xfd8c => Some("SERCTL"),
        0xfd8d => Some("SERDAT"),
        0xfd90 => Some("SDONEACK"),
        0xfd91 => Some("CPUSLEEP"),
        0xfd92 => Some("DISPCTL"),
        0xfd93 => Some("PBKUP"),
        0xfd94 => Some("DISPADRL"),
        0xfd95 => Some("DISPADRH"),
        0xfd9c => Some("MTEST0"),
        0xfd9d => Some("MTEST1"),
        0xfd9e => Some("MTEST2"),
        0xfda0 => Some("GREEN0"),
        0xfda1 => Some("GREEN1"),
        0xfda2 => Some("GREEN2"),
        0xfda3 => Some("GREEN3"),
        0xfda4 => Some("GREEN4"),
        0xfda5 => Some("GREEN5"),
        0xfda6 => Some("GREEN6"),
        0xfda7 => Some("GREEN7"),
        0xfda8 => Some("GREEN8"),
        0xfda9 => Some("GREEN9"),
        0xfdaa => Some("GREENA"),
        0xfdab => Some("GREENB"),
        0xfdac => Some("GREENC"),
        0xfdad => Some("GREEND"),
        0xfdae => Some("GREENE"),
        0xfdaf => Some("GREENF"),
        0xfdb0 => Some("BLUERED0"),
        0xfdb1 => Some("BLUERED1"),
        0xfdb2 => Some("BLUERED2"),
        0xfdb3 => Some("BLUERED3"),
        0xfdb4 => Some("BLUERED4"),
        0xfdb5 => Some("BLUERED5"),
        0xfdb6 => Some("BLUERED6"),
        0xfdb7 => Some("BLUERED7"),
        0xfdb8 => Some("BLUERED8"),
        0xfdb9 => Some("BLUERED9"),
        0xfdba => Some("BLUEREDA"),
        0xfdbb => Some("BLUEREDB"),
        0xfdbc => Some("BLUEREDC"),
        0xfdbd => Some("BLUEREDD"),
        0xfdbe => Some("BLUEREDE"),
        0xfdbf => Some("BLUEREDF"),
        // Memory map control
        0xfff9 => Some("MAPCTL"),
        _ => None,
    }
}

/// Resolve an Atari Lynx hardware register name or alias (case-insensitive) to its 16-bit address.
#[must_use]
pub fn lynx_io_register_address(name: &str) -> Option<u16> {
    const ALIASES: &[(&str, u16)] = &[
        ("VIDBAS", 0xfc08),
        ("COLLBAS", 0xfc0a),
        ("SCBNEXT", 0xfc10),
        ("SPRDLINE", 0xfc12),
        ("HPOSSTRT", 0xfc14),
        ("VPOSSTRT", 0xfc16),
        ("SPRHSIZ", 0xfc18),
        ("SPRVSIZ", 0xfc1a),
        ("STRETCH", 0xfc1c),
        ("TILT", 0xfc1e),
        ("COLLOFF", 0xfc24),
        ("DISPADR", 0xfd94),
        ("ATTENA", 0xfd40),
        ("ATTENB", 0xfd41),
        ("ATTENC", 0xfd42),
        ("ATTEND", 0xfd43),
    ];
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(&(_, addr)) = ALIASES
        .iter()
        .find(|&&(alias, _)| alias.eq_ignore_ascii_case(trimmed))
    {
        return Some(addr);
    }
    for addr in (0xfc00_u16..=0xfdff).chain(core::iter::once(0xfff9)) {
        if let Some(reg) = lynx_io_register_name(addr)
            && reg.eq_ignore_ascii_case(trimmed)
        {
            return Some(addr);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_names_and_aliases_round_trip() {
        assert_eq!(lynx_io_register_name(0xfc91), Some("SPRGO"));
        assert_eq!(lynx_io_register_name(0xfd91), Some("CPUSLEEP"));
        assert_eq!(lynx_io_register_name(0xfd92), Some("DISPCTL"));
        assert_eq!(lynx_io_register_name(0xfda0), Some("GREEN0"));
        assert_eq!(lynx_io_register_name(0xfff9), Some("MAPCTL"));
        assert_eq!(lynx_io_register_name(0xfc30), None);
        assert_eq!(lynx_io_register_address("sprgo"), Some(0xfc91));
        assert_eq!(lynx_io_register_address("CPUSLEEP"), Some(0xfd91));
        assert_eq!(lynx_io_register_address("dispadr"), Some(0xfd94));
        assert_eq!(lynx_io_register_address("mapctl"), Some(0xfff9));
    }

    #[test]
    fn categories_and_owners_indices_match_all() {
        for (slot, owner) in LynxBusOwner::ALL.into_iter().enumerate() {
            assert_eq!(owner.index(), slot);
        }
        for (slot, category) in LynxEventCategory::ALL.into_iter().enumerate() {
            assert_eq!(category.index(), slot);
        }
        assert_eq!(
            LynxEventKind::RegisterAccess {
                address: 0xfc91,
                value: 1,
                write: true,
                wait_ticks: 0,
                duration_ticks: 5,
            }
            .category(),
            LynxEventCategory::SuzyAccess
        );
        assert_eq!(
            LynxEventKind::RegisterAccess {
                address: 0xfff9,
                value: 0x0c,
                write: true,
                wait_ticks: 0,
                duration_ticks: 5,
            }
            .category(),
            LynxEventCategory::MikeyAccess
        );
    }

    #[test]
    fn frame_budget_balance_and_basis_points() {
        let budget = LynxFrameBudget {
            total_ticks: LYNX_NOMINAL_FRAME_TICKS,
            cpu_ticks: 200_000,
            suzy_ticks: 38_424,
            suzy_dma_handshake_ticks: 100,
            lcd_dma_ticks: 28_588,
            refresh_ticks: 108,
            idle_ticks: 0,
            cpu_sleep_ticks: 40_000,
            cpu_awake_ticks: LYNX_NOMINAL_FRAME_TICKS - 40_000,
            cpu_stalled_ticks: 27_120,
            suzy_lcd_dma_ticks: 1_576,
            lcd_dma_bursts: 1_021,
            refresh_count: 27,
            sleep_intervals: 2,
            irq_counts: [105, 0, 1, 0, 0, 0, 0, 0],
        };
        assert!(budget.is_balanced());
        assert_eq!(budget.suzy_work_ticks(), 38_324);
        assert_eq!(share_basis_points(0, 0), 0);
        assert_eq!(share_basis_points(1, 2), 5_000);
        assert_eq!(share_basis_points(1, 4), 2_500);
        assert_eq!(budget.basis_points(budget.total_ticks), 10_000);
    }
}

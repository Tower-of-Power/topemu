// SPDX-License-Identifier: MPL-2.0
//! Peek-only NES board panel view and passive `A12` edge ring buffer
//! (`#722`, `ADR-0029` §§6.1, 8).
//!
//! # Overview
//!
//! - [`NesBoardView`] combines the strictly peek-only [`NesBoardSnapshot`]
//!   (live PRG/CHR/nametable bank maps across all merged boards plus mapper
//!   IRQ counter/reload state) with the optional opt-in [`NesA12LogView`].
//! - [`NesA12EdgeLog`] is owned by [`super::nes::NesSharedObserver`], never
//!   serialized into savestates, rewound atomically on speculative passes, and
//!   compiled out of `Play` with zero overhead.
//!
//! # References
//!
//! 1. `crates/top-core/src/nes/board_view.rs:1-515`.
//! 2. `crates/top-session/src/debug/nes_events.rs:1-462`.

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    Time,
    nes::{NesBoardSnapshot, NesDebugView},
};

/// Maximum number of `A12` transitions retained by the passive edge log.
pub const MAX_NES_A12_LOG: usize = 4_096;

/// Direction of a PPU `A12` bus-line transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesA12EdgeDirection {
    /// `A12` transitioned from `0` (`$0xxx`/`$2xxx`) to `1` (`$1xxx`/`$3xxx`).
    Rising,
    /// `A12` transitioned from `1` (`$1xxx`/`$3xxx`) to `0` (`$0xxx`/`$2xxx`).
    Falling,
}

/// One passively recorded PPU `A12` edge on the NES bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesA12EdgeEntry {
    /// Monotonic sequence number within the current `A12` log epoch.
    pub seq: u64,
    /// Half-master NES timestamp of the PPU address transition.
    pub at: Time,
    /// CPU `M2` cycle counter at the transition.
    pub m2_cycle: u64,
    /// PPU scanline on the active profile's dot grid.
    pub line: u16,
    /// PPU dot within the scanline (`0..341`).
    pub dot: u16,
    /// 14-bit PPU address observed on the external bus (`$0000..=$3FFF`).
    pub address: u16,
    /// Transition direction (`Rising` or `Falling`).
    pub direction: NesA12EdgeDirection,
    /// `true` for rendering fetches, `false` for CPU `$2006`/`$2007` or blanking updates.
    pub render: bool,
    /// `true` when an `MMC3`-family board clocked its IRQ counter on this edge.
    pub irq_clocked: bool,
    /// `MMC3` consecutive low-`M2` edge count immediately prior to this edge (`0..=3`).
    pub a12_low_edges: u8,
}

/// Owned snapshot of the passive `A12` edge ring buffer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesA12LogView {
    /// Capture epoch incremented on enable, clear, disable, or timeline discontinuity.
    pub epoch: u64,
    /// Current machine cut when the view was captured.
    pub cut: Time,
    /// Retained `A12` edge entries, oldest first.
    pub entries: Vec<NesA12EdgeEntry>,
    /// Number of oldest entries evicted past [`MAX_NES_A12_LOG`].
    pub dropped: u64,
}

/// Complete peek-only NES board panel snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesBoardView {
    /// Current machine cut.
    pub cut: Time,
    /// Current CPU `M2` cycle counter.
    pub m2_cycle: u64,
    /// Live PRG/CHR/nametable bank map, IRQ counter/reload state, and board latches.
    pub board: NesBoardSnapshot,
    /// Retained `A12` edge log when passive `A12` logging is enabled, else `None`.
    pub a12_log: Option<NesA12LogView>,
}

#[derive(Clone, Copy)]
pub(crate) struct PendingA12Edge {
    pub(crate) m2_cycle: u64,
    pub(crate) line: u16,
    pub(crate) dot: u16,
    pub(crate) address: u16,
    pub(crate) direction: NesA12EdgeDirection,
    pub(crate) render: bool,
    pub(crate) irq_clocked: bool,
    pub(crate) a12_low_edges: u8,
}

/// Session-owned bounded `A12` edge ring buffer. Never serialized into savestates.
pub(crate) struct NesA12EdgeLog {
    epoch: u64,
    next_seq: u64,
    last_high: Option<bool>,
    entries: VecDeque<NesA12EdgeEntry>,
    dropped: u64,
}

impl NesA12EdgeLog {
    #[must_use]
    pub(crate) const fn new(epoch: u64, initial_high: bool) -> Self {
        Self {
            epoch,
            next_seq: 0,
            last_high: Some(initial_high),
            entries: VecDeque::new(),
            dropped: 0,
        }
    }

    #[must_use]
    pub(crate) const fn last_high(&self) -> Option<bool> {
        self.last_high
    }

    pub(crate) fn set_baseline(&mut self, high: bool) {
        if self.last_high.is_none() {
            self.last_high = Some(high);
        }
    }

    pub(crate) fn clear(&mut self, epoch: u64, baseline: Option<bool>) {
        self.epoch = epoch;
        self.next_seq = 0;
        self.last_high = baseline;
        self.entries.clear();
        self.dropped = 0;
    }

    pub(crate) fn truncate_from(&mut self, target: Time, baseline: bool) {
        self.entries.retain(|entry| entry.at.edge < target.edge);
        self.last_high = Some(baseline);
    }

    pub(crate) fn retain_pass(&mut self, from: Time, end: Time, pending: &[(u64, PendingA12Edge)]) {
        if end.edge <= from.edge {
            return;
        }
        for &(edge, raw) in pending {
            if edge < from.edge || edge >= end.edge {
                continue;
            }
            let seq = self.next_seq;
            self.next_seq = seq.wrapping_add(1);
            if self.entries.len() == MAX_NES_A12_LOG {
                self.entries.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.entries.push_back(NesA12EdgeEntry {
                seq,
                at: Time::nes(edge),
                m2_cycle: raw.m2_cycle,
                line: raw.line,
                dot: raw.dot,
                address: raw.address,
                direction: raw.direction,
                render: raw.render,
                irq_clocked: raw.irq_clocked,
                a12_low_edges: raw.a12_low_edges,
            });
            self.last_high = Some(raw.direction == NesA12EdgeDirection::Rising);
        }
    }

    #[must_use]
    pub(crate) fn view(&self, cut: Time) -> NesA12LogView {
        NesA12LogView {
            epoch: self.epoch,
            cut,
            entries: self.entries.iter().copied().collect(),
            dropped: self.dropped,
        }
    }
}

/// Sample the current PPU `A12` level strictly peek-only for log initialization.
#[must_use]
pub(crate) fn initial_a12_high(view: NesDebugView<'_>) -> bool {
    view.board_snapshot()
        .irq
        .mmc3_a12_high()
        .unwrap_or_else(|| (view.state().v & 0x1000) != 0)
}

/// Build a peek-only [`NesBoardView`] from the immutable core view and optional log.
#[must_use]
pub(crate) fn build_board_view(
    view: NesDebugView<'_>,
    cut: Time,
    a12_log: Option<NesA12LogView>,
) -> NesBoardView {
    NesBoardView {
        cut,
        m2_cycle: view.cpu_cycle(),
        board: view.board_snapshot(),
        a12_log,
    }
}

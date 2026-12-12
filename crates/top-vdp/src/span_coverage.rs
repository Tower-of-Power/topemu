// SPDX-License-Identifier: MPL-2.0
//! Test-only branch counts, isolated per test thread and outside machine state.
extern crate std;
use core::cell::Cell;

#[derive(Clone, Copy, Debug, Default)]
pub struct Hits {
    pub with_output: u64,
    pub without_output: u64,
    pub quiet_slots: u64,
    pub packed: u64,
    pub gain_or_blank: u64,
    pub group_bus: u64,
    pub direct_groups: u64,
    pub multi_group: u64,
    pub group: u64,
    pub edge_dots: u64,
    pub program: u64,
    pub tail_latch: u64,
    pub tail_scan: u64,
    pub tail: u64,
    pub short: u64,
    pub blank: u64,
    pub border: u64,
    pub queued: u64,
    pub scalar: u64,
    pub dma_full: u64,
    pub dma_space: u64,
}

std::thread_local!(static HITS: Cell<Hits> = Cell::default());

pub(crate) fn record(f: impl FnOnce(&mut Hits)) {
    HITS.with(|counts| {
        let mut hits = counts.get();
        f(&mut hits);
        counts.set(hits);
    });
}

#[must_use]
pub fn take() -> Hits {
    HITS.with(Cell::take)
}

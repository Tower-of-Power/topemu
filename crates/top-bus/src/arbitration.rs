// SPDX-License-Identifier: MPL-2.0
//! Single-clock arbitration for a CPU and DMA channels (ADR-0032).
//!
//! 1. A held DMA grant wakes at its raw effect tick.
//! 2. Otherwise an atomic CPU lock or device ineligibility gives no wakeup.
//! 3. Otherwise wake at max(cursor, CPU end), even after CPU retirement.
//! 4. After committing due effects, a fresh grant requires a wakeup now,
//!    an inactive CPU and no outstanding grant.
//!
//! Process channels in board service order, refreshing the view after each
//! change. All times are absolute ticks in the same domain.

use crate::MasterId;

/// Several device channels can share one master for accounting and masks.
/// Array order defines service order independently of numeric identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaChannel<K> {
    /// Device-local channel identity used for dispatch.
    pub key: K,
    /// Bus identity used for attribution and resource masks.
    pub master: MasterId,
}

/// Transient view of a resource with one outstanding DMA grant at most.
/// The board retains lock ownership across both halves of a CPU RMW.
/// A posted CPU retry can outlive the grant until the CPU issues again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedBus {
    /// End of the current or most recently retired CPU cycle.
    pub cpu_end: u64,
    /// The CPU still owns an in-flight cycle.
    pub cpu_active: bool,
    /// Atomic ownership persists between the read and write cycles.
    pub cpu_locked: bool,
    /// Effect tick of a held DMA grant, cleared at commit.
    pub dma_effect: Option<u64>,
}

impl SharedBus {
    #[must_use]
    #[inline]
    pub fn dma_wakeup(self, cursor: u64, eligible: bool) -> Option<u64> {
        self.dma_effect
            .or_else(|| (eligible && !self.cpu_locked).then_some(cursor.max(self.cpu_end)))
    }

    /// Check again after retiring any grant due on this edge.
    #[must_use]
    #[inline]
    pub fn can_grant(self, at: u64, eligible: bool) -> bool {
        !self.cpu_active && self.dma_effect.is_none() && self.dma_wakeup(at, eligible) == Some(at)
    }

    /// Only fresh CPU issues wait. Replay an existing grant first.
    #[must_use]
    #[inline]
    pub fn cpu_retry(self) -> Option<u64> {
        self.dma_effect
    }

    /// Use the stored retry tick even if the DMA effect just committed.
    #[must_use]
    #[inline]
    pub fn cpu_wakeup(now: u64, retry: Option<u64>) -> u64 {
        now.max(retry.unwrap_or(0))
    }
}

/// Earliest event before an exclusive execution horizon.
#[derive(Clone, Copy, Debug)]
pub struct Deadline {
    horizon: u64,
    next: u64,
}

impl Deadline {
    #[must_use]
    #[inline]
    pub fn new(horizon: u64) -> Self {
        Self {
            horizon,
            next: horizon,
        }
    }

    #[inline]
    pub fn include(&mut self, tick: Option<u64>) {
        if let Some(tick) = tick {
            self.next = self.next.min(tick);
        }
    }

    #[must_use]
    #[inline]
    pub fn next_at(self, cursor: u64) -> Option<u64> {
        let at = cursor.max(self.next);
        (at < self.horizon).then_some(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizon_is_exclusive_and_overdue_events_run_now() {
        let mut d = Deadline::new(10);
        for tick in [None, Some(11), Some(10)] {
            d.include(tick);
            assert_eq!(d.next_at(0), None);
        }
        for tick in [8, 3, 9, 3] {
            d.include(Some(tick));
        }
        assert_eq!(d.next_at(0), Some(3));
        assert_eq!(d.next_at(7), Some(7));
        assert_eq!(d.next_at(10), None);
    }

    #[test]
    fn first_grant_blocks_the_next_channel_on_the_same_master() {
        let channels = [0, 1].map(|key| DmaChannel { key, master: 4 });
        let mut bus = SharedBus {
            cpu_end: 5,
            cpu_active: true,
            cpu_locked: false,
            dma_effect: None,
        };
        assert_eq!(bus.dma_wakeup(3, true), Some(5));
        assert!(!bus.can_grant(5, true));
        bus.cpu_active = false;
        bus.cpu_locked = true;
        assert_eq!(bus.dma_wakeup(5, true), None);
        bus.cpu_locked = false;
        let mut winner = None;
        for channel in channels {
            if bus.can_grant(5, true) {
                winner = Some(channel);
                bus.dma_effect = Some(8);
            }
        }
        assert_eq!(winner, Some(channels[0]));
        assert_eq!(bus.dma_wakeup(9, false), Some(8));
        let retry = bus.cpu_retry();
        bus.dma_effect = None;
        assert_eq!(bus.cpu_retry(), None);
        assert_eq!(SharedBus::cpu_wakeup(6, retry), 8);
        assert_eq!(SharedBus::cpu_wakeup(9, retry), 9);
    }
}

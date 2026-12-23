// SPDX-License-Identifier: MPL-2.0
//! Validated refresh prediction for synchronized windows (issue 1011).
//!
//! A presenter that has no presentation timestamp still sees one thing: when
//! each synchronized presentation came back to the shell. That return is not
//! a scanout time. A blocking swap returns some time after the event the
//! window system waited for, and a swap that does not block returns at once.
//! [`RefreshPredictor`] therefore never adds a period to a single return. It
//! watches consecutive returns and offers an estimate only while they prove
//! a cadence against the refresh rate the display announces.
//!
//! # What is validated
//!
//! 1. **Each gap.** The time between two returns must be a whole number of
//!    announced refresh periods, within an eighth of a period, and at least
//!    the refreshes the presentation said it occupies ([`SyncedPresent`]).
//!    A shorter gap is a swap that did not wait. A gap of more than
//!    [`GAP_LIMIT`] presentations is stale. Either starts the window again.
//! 2. **The window.** [`WINDOW`] consecutive returns must lie on one grid of
//!    the announced period, all within an eighth of a period of the earliest
//!    phase. A display that runs at another rate than it announces drifts
//!    off the grid and fails here.
//!
//! A change of refresh rate or of the swap plan, a presentation that was
//! not synchronized, a lost surface and a window that could not be drawn
//! all call [`RefreshPredictor::reset`]. The estimate comes back after
//! [`WINDOW`] new returns.
//!
//! # What the estimate is
//!
//! [`RefreshPredictor::next_boundary_ns`] is the grid point by which the
//! next content field must be submitted: the grid point of the last return
//! plus one swap interval. With one interval-`n` swap per field that is `n`
//! refreshes later; with `n` interval-one swaps of the same picture it is
//! one refresh after the last of them. The grid's phase is the least late
//! return in the window, so one slow return does not move it.
//!
//! # Error bounds and what is not claimed
//!
//! - The estimate lies on the cadence of the returns, within an eighth of a
//!   refresh period of every return in the window (2.08 ms at 60 Hz). That
//!   is the validation threshold, so it bounds the estimate's own spread.
//! - The phase between a return and the physical vertical blank is **not**
//!   established here. The estimate is late by the shortest latency between
//!   the event the swap waited for and its return, and on a composited
//!   desktop that event is the compositor's own schedule, whose deadline for
//!   the next picture lies before the vertical blank by an amount this type
//!   cannot see.
//! - It is an estimate. A presenter must not copy it into a measured
//!   timestamp ([`crate::PresentFeedback::presented_ns`]).
//!
//! # Platform support
//!
//! The predictor is platform-neutral and is fed by the shell. The SDL
//! renderer reports its swap plan on every platform
//! ([`crate::GfxBackend::synced_present`]). No platform advertises
//! [`crate::BackendCaps::timing`] from it yet, and the desktop does not pass
//! the estimate to the runtime's frame delay: the phase above has to be
//! measured on a real display first.
//!
//! # Validating on a real display
//!
//! 1. Run a game whose field rate the display matches, with `VSync` on and
//!    the performance overlay or a recording open, for a minute.
//! 2. Log, per presentation, the submit time, the return time and the
//!    estimate: the `frame` rows of a performance recording carry them as
//!    `present_submitted_ns`, `host_ns` and `vblank_estimate_ns`
//!    (`docs/tools/performance-recordings.md`).
//!    The estimate must be present after sixteen presentations
//!    and stay present; every return must fall within an eighth of a period
//!    after a grid point.
//! 3. Submit later and later within the field (a deliberate delay before
//!    the present) until a presentation takes one refresh more. The delay
//!    at which that happens, taken from the estimate, is the platform's
//!    deadline offset. Frame delay may use the estimate on that platform
//!    with a margin larger than that offset, and only then.
//! 4. Repeat on a display at twice the field rate, and after moving the
//!    window to another display, minimizing and restoring it.
use std::collections::VecDeque;

use crate::Ratio;

/// How one synchronized presentation used the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncedPresent {
    /// Display refreshes each swap waited for: its swap interval.
    pub interval: u32,
    /// Swaps of the same picture in the presentation.
    pub swaps: u32,
}

impl SyncedPresent {
    /// Display refreshes the presentation occupies.
    #[must_use]
    pub fn refreshes(self) -> u64 {
        u64::from(self.interval) * u64::from(self.swaps)
    }
}

/// Consecutive returns that must hold the cadence before an estimate.
pub const WINDOW: usize = 16;
/// Presentations a gap may span before the window is stale.
pub const GAP_LIMIT: u64 = 8;
/// A return may be this share of a refresh period off the grid.
const TOLERANCE: u64 = 8;

/// See the module documentation.
#[derive(Clone, Debug, Default)]
pub struct RefreshPredictor {
    /// The announced refresh period in nanoseconds; 0 with no window.
    period_ns: u64,
    plan: Option<SyncedPresent>,
    /// Each return and the refreshes counted up to it, oldest first.
    returns: VecDeque<(u64, u64)>,
}

/// The period of `refresh` in nanoseconds, if it is a rate.
fn period_ns(refresh: Ratio) -> Option<u64> {
    let nanos = u128::from(refresh.denominator.get()) * 1_000_000_000;
    let period = nanos.checked_div(u128::from(refresh.numerator))?;
    u64::try_from(period)
        .ok()
        .filter(|period| *period >= TOLERANCE)
}

impl RefreshPredictor {
    /// Forget every return: the cadence has to be proven again.
    pub fn reset(&mut self) {
        self.period_ns = 0;
        self.plan = None;
        self.returns.clear();
    }

    /// A synchronized presentation came back at `returned_ns`, on the clock
    /// the estimate is wanted on. `refresh` is the rate the display
    /// announces and `plan` what the presenter asked of it.
    pub fn returned(&mut self, returned_ns: u64, refresh: Ratio, plan: SyncedPresent) {
        let Some(period) = period_ns(refresh).filter(|_| plan.refreshes() != 0) else {
            self.reset();
            return;
        };
        if self.period_ns != period || self.plan != Some(plan) {
            self.reset();
            self.period_ns = period;
            self.plan = Some(plan);
        }
        let Some(&(last, count)) = self.returns.back() else {
            self.returns.push_back((returned_ns, 0));
            return;
        };
        let refreshes = returned_ns
            .checked_sub(last)
            .map(|gap| (gap, gap.saturating_add(period / 2) / period))
            .filter(|&(gap, refreshes)| {
                refreshes >= plan.refreshes()
                    && refreshes <= GAP_LIMIT.saturating_mul(plan.refreshes())
                    && gap.abs_diff(refreshes.saturating_mul(period)) <= period / TOLERANCE
            })
            .map(|(_, refreshes)| refreshes);
        let Some(refreshes) = refreshes else {
            // Not this cadence: this return starts the next window.
            self.returns.clear();
            self.returns.push_back((returned_ns, 0));
            return;
        };
        if self.returns.len() == WINDOW {
            self.returns.pop_front();
        }
        self.returns.push_back((returned_ns, count + refreshes));
    }

    /// The estimated grid point by which the next content field must be
    /// submitted, on the clock of [`Self::returned`]. `None` until
    /// [`WINDOW`] consecutive returns hold one grid, and again as soon as
    /// they do not.
    #[must_use]
    pub fn next_boundary_ns(&self) -> Option<u64> {
        let plan = self.plan?;
        if self.returns.len() < WINDOW {
            return None;
        }
        let &(first, base) = self.returns.front()?;
        let &(_, count) = self.returns.back()?;
        let period = i128::from(self.period_ns);
        // How late each return is against the grid through the first one.
        let offset = |&(returned, refreshes): &(u64, u64)| {
            i128::from(returned) - i128::from(first) - i128::from(refreshes - base) * period
        };
        let earliest = self.returns.iter().map(offset).min()?;
        let latest = self.returns.iter().map(offset).max()?;
        if latest - earliest > period / i128::from(TOLERANCE) {
            return None;
        }
        let boundary = i128::from(first)
            + i128::from(count - base) * period
            + earliest
            + i128::from(plan.interval) * period;
        u64::try_from(boundary).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{GAP_LIMIT, RefreshPredictor, SyncedPresent, WINDOW};
    use crate::Ratio;
    use std::num::NonZeroU64;

    const HZ60: Ratio = Ratio {
        numerator: 60,
        denominator: NonZeroU64::MIN,
    };
    const HZ120: Ratio = Ratio {
        numerator: 120,
        denominator: NonZeroU64::MIN,
    };
    /// 60 Hz and 120 Hz periods as the predictor rounds them.
    const P60: u64 = 16_666_666;
    const P120: u64 = 8_333_333;
    const START: u64 = 5_000_000;
    const ONE: SyncedPresent = SyncedPresent {
        interval: 1,
        swaps: 1,
    };

    /// Feed `lateness.len()` returns, `step` apart, each late by its entry.
    fn feed(
        predictor: &mut RefreshPredictor,
        refresh: Ratio,
        plan: SyncedPresent,
        step: u64,
        lateness: &[u64],
    ) -> u64 {
        let mut last = 0;
        for (index, late) in lateness.iter().enumerate() {
            last = START + index as u64 * step + late;
            predictor.returned(last, refresh, plan);
        }
        last
    }

    #[test]
    fn no_estimate_before_the_window_is_full() {
        let mut predictor = RefreshPredictor::default();
        assert_eq!(predictor.next_boundary_ns(), None);
        feed(&mut predictor, HZ60, ONE, P60, &[0; WINDOW - 1]);
        assert_eq!(predictor.next_boundary_ns(), None);
        predictor.returned(START + (WINDOW as u64 - 1) * P60, HZ60, ONE);
        assert_eq!(
            predictor.next_boundary_ns(),
            Some(START + WINDOW as u64 * P60)
        );
    }

    /// 60 Hz content on a 60 Hz display: the boundary is one refresh on.
    #[test]
    fn sixty_on_sixty_predicts_the_next_refresh() {
        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ60, ONE, P60, &[0; 40]);
        assert_eq!(predictor.next_boundary_ns(), Some(last + P60));
    }

    /// 60 Hz content on a 120 Hz display. One interval-two swap leaves two
    /// refreshes to the boundary; two interval-one swaps of one picture
    /// leave one, counted from the second swap.
    #[test]
    fn sixty_on_one_twenty_counts_the_refreshes_of_the_plan() {
        let two = SyncedPresent {
            interval: 2,
            swaps: 1,
        };
        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ120, two, 2 * P120, &[0; WINDOW]);
        assert_eq!(predictor.next_boundary_ns(), Some(last + 2 * P120));

        let repeated = SyncedPresent {
            interval: 1,
            swaps: 2,
        };
        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ120, repeated, 2 * P120, &[0; WINDOW]);
        assert_eq!(predictor.next_boundary_ns(), Some(last + P120));
    }

    /// Returns that are late by different amounts keep the grid of the
    /// least late one: a slow return does not move the estimate.
    #[test]
    fn jitter_keeps_the_earliest_phase() {
        let lateness: Vec<u64> = (0..WINDOW as u64).map(|i| (i % 4) * 300_000).collect();
        assert_eq!(lateness[WINDOW - 1], 900_000);
        let mut predictor = RefreshPredictor::default();
        feed(&mut predictor, HZ60, ONE, P60, &lateness);
        assert_eq!(
            predictor.next_boundary_ns(),
            Some(START + WINDOW as u64 * P60)
        );
    }

    /// A return a quarter of a period late is not on the grid: the window
    /// starts again and there is no estimate until it is full.
    #[test]
    fn a_return_off_the_grid_withdraws_the_estimate() {
        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ60, ONE, P60, &[0; WINDOW]);
        assert!(predictor.next_boundary_ns().is_some());
        let off = last + P60 + P60 / 4;
        predictor.returned(off, HZ60, ONE);
        assert_eq!(predictor.next_boundary_ns(), None);
        for index in 1..WINDOW as u64 - 1 {
            predictor.returned(off + index * P60, HZ60, ONE);
            assert_eq!(predictor.next_boundary_ns(), None);
        }
        predictor.returned(off + (WINDOW as u64 - 1) * P60, HZ60, ONE);
        assert_eq!(
            predictor.next_boundary_ns(),
            Some(off + WINDOW as u64 * P60)
        );
    }

    /// Swaps that do not wait return far sooner than a refresh apart, and
    /// never become a cadence.
    #[test]
    fn swaps_that_do_not_block_give_no_estimate() {
        let mut predictor = RefreshPredictor::default();
        feed(&mut predictor, HZ60, ONE, 1_000_000, &[0; 200]);
        assert_eq!(predictor.next_boundary_ns(), None);
        // Nor does a plan of two refreshes that comes back after one.
        let two = SyncedPresent {
            interval: 1,
            swaps: 2,
        };
        let mut predictor = RefreshPredictor::default();
        feed(&mut predictor, HZ120, two, P120, &[0; 200]);
        assert_eq!(predictor.next_boundary_ns(), None);
    }

    /// A presentation that took one refresh more is still on the grid.
    #[test]
    fn a_late_field_stays_on_the_grid() {
        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ60, ONE, P60, &[0; WINDOW]);
        predictor.returned(last + 2 * P60, HZ60, ONE);
        assert_eq!(predictor.next_boundary_ns(), Some(last + 3 * P60));
    }

    /// A gap longer than the limit is stale, and so is a clock that went
    /// back: neither is extended from.
    #[test]
    fn a_stale_or_backward_return_starts_again() {
        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ60, ONE, P60, &[0; WINDOW]);
        predictor.returned(last + (GAP_LIMIT + 1) * P60, HZ60, ONE);
        assert_eq!(predictor.next_boundary_ns(), None);

        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ60, ONE, P60, &[0; WINDOW]);
        predictor.returned(last - 1, HZ60, ONE);
        assert_eq!(predictor.next_boundary_ns(), None);
    }

    /// Another display, another plan and an explicit reset (minimize,
    /// restore, a lost device, an unsynchronized presentation) all forget
    /// the cadence.
    #[test]
    fn a_change_of_display_or_plan_and_a_reset_forget_the_cadence() {
        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ60, ONE, P60, &[0; WINDOW]);
        predictor.returned(last + P60, HZ120, ONE);
        assert_eq!(predictor.next_boundary_ns(), None);

        let mut predictor = RefreshPredictor::default();
        let last = feed(&mut predictor, HZ120, ONE, 2 * P120, &[0; WINDOW]);
        let two = SyncedPresent {
            interval: 2,
            swaps: 1,
        };
        predictor.returned(last + 2 * P120, HZ120, two);
        assert_eq!(predictor.next_boundary_ns(), None);

        let mut predictor = RefreshPredictor::default();
        feed(&mut predictor, HZ60, ONE, P60, &[0; WINDOW]);
        predictor.reset();
        assert_eq!(predictor.next_boundary_ns(), None);
    }

    /// A display that announces 60 Hz and runs at 59 Hz drifts off the
    /// announced grid inside the window: no estimate is made from it.
    #[test]
    fn a_display_off_its_announced_rate_gives_no_estimate() {
        let mut predictor = RefreshPredictor::default();
        feed(&mut predictor, HZ60, ONE, 1_000_000_000 / 59, &[0; 200]);
        assert_eq!(predictor.next_boundary_ns(), None);
    }

    /// A rate that is not one, or a plan of no refreshes, is refused.
    #[test]
    fn a_degenerate_rate_or_plan_is_refused() {
        let none = Ratio {
            numerator: 0,
            denominator: NonZeroU64::MIN,
        };
        let empty = SyncedPresent {
            interval: 0,
            swaps: 1,
        };
        let mut predictor = RefreshPredictor::default();
        feed(&mut predictor, none, ONE, P60, &[0; WINDOW]);
        assert_eq!(predictor.next_boundary_ns(), None);
        feed(&mut predictor, HZ60, empty, P60, &[0; WINDOW]);
        assert_eq!(predictor.next_boundary_ns(), None);
    }
}

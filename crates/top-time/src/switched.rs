// SPDX-License-Identifier: MPL-2.0
//! A clock whose rate changes while the machine runs (ADR-0099).
//!
//! The reference grid of the family never changes its rate. The switched clock
//! counts its own edges from power on, and an [`Epoch`] says where they lie on
//! that grid. A change starts a new epoch. This is a model of time and has no
//! registers.
//!
//! 1. A change happens on an edge that falls on a whole reference tick, so the
//!    new epoch starts without a phase and nothing is rounded.
//! 2. That edge ends the last period of the old length and starts the first of
//!    the new one. It has the same instant in both epochs.
//! 3. One earlier epoch is kept. The number of an edge says which of the two it
//!    belongs to, so a stamp from before the change needs no tag. A second
//!    change is refused while a stamp or an input that has not been delivered
//!    still needs the epoch it would drop.
//! 4. Products stay below 2^128. An instant has a numerator below 2^96 and a
//!    denominator below 2^31, the bounds of ADR-0002 §2.3.
//!
//! # References
//!
//! - `docs/adr/0099-runtime-clock-rate-changes.md`, the contract.
//! - `docs/adr/0002-timebase-and-scheduling.md:260-297`, the conditions that a
//!   change of ratio has to meet.
//! - `docs/adr/0056-saturn-family.md:76-103`, the first machine with one.

use core::cmp::Ordering;

use crate::Epoch;

/// Why a change was refused. The clock is then as it was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwitchError {
    /// The ratio is not reduced, is zero, or has a term of 2^31 or more.
    Ratio,
    /// Something still stands before the change made last. Try again when it
    /// has passed that edge.
    HistoryInUse,
    /// The edge lies before one that was already used.
    Passed,
    /// The edge is not on a whole reference tick. See
    /// [`SwitchedClock::next_whole_tick`].
    OffTick,
    /// The instant of the edge does not fit the reference grid.
    Range,
}

/// The edges of one clock on a fixed reference grid, across changes of rate.
///
/// Reference times are bare tick counts here. The owner takes them from its
/// timebase, which knows the domain and the horizon.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SwitchedClock {
    before: Epoch,
    now: Epoch,
}

impl SwitchedClock {
    /// A clock that has not changed yet. `None` when `epoch` has a phase.
    #[must_use]
    pub fn power_on(epoch: Epoch) -> Option<Self> {
        Self::restore([epoch; 2])
    }

    /// Check two saved epochs, oldest first. `None` when the later one does not
    /// start on an edge of the earlier one at the same instant.
    ///
    /// The owner also checks that its hardware can select both ratios.
    #[must_use]
    pub fn restore([before, now]: [Epoch; 2]) -> Option<Self> {
        let edges = now.edge_origin.checked_sub(before.edge_origin)?;
        let ticks = now.ref_origin.checked_sub(before.ref_origin)?;
        let meet = u128::from(edges) * u128::from(before.num)
            == u128::from(ticks) * u128::from(before.den);
        (before.phase == 0 && now.phase == 0 && meet).then_some(Self { before, now })
    }

    /// The whole state, oldest first, for [`Self::restore`].
    #[must_use]
    pub const fn epochs(&self) -> [Epoch; 2] {
        [self.before, self.now]
    }

    /// The first edge at or after `edge` that lies on a whole reference tick.
    /// `None` before the change made last, or past the last edge.
    #[must_use]
    pub fn next_whole_tick(&self, edge: u64) -> Option<u64> {
        edge.checked_sub(self.now.edge_origin)?
            .checked_next_multiple_of(self.now.den)?
            .checked_add(self.now.edge_origin)
    }

    /// Give every period from edge `at` on the length `num / den` ticks.
    ///
    /// `live` lists what still stands on this clock:
    ///
    /// - the position of every owner;
    /// - every stamp not yet consumed, the oldest as well as the latest;
    /// - both [`Self::edges_around`] the instant that each device on another
    ///   clock has reached, and each of its inputs not yet delivered.
    ///
    /// A deadline that has not come is not among them.
    ///
    /// # Errors
    /// [`SwitchError`] says why the change cannot be made at `at`.
    pub fn switch(
        &mut self,
        at: u64,
        (num, den): (u64, u64),
        live: &[u64],
    ) -> Result<(), SwitchError> {
        if live.iter().any(|&edge| edge < self.now.edge_origin) {
            return Err(SwitchError::HistoryInUse);
        }
        if at < self.now.edge_origin || live.iter().any(|&edge| edge > at) {
            return Err(SwitchError::Passed);
        }
        if self.next_whole_tick(at) != Some(at) {
            return Err(SwitchError::OffTick);
        }
        let (ticks, one) = self.now.rational(at);
        let tick = u64::try_from(ticks / one).map_err(|_| SwitchError::Range)?;
        let next = Epoch::new(tick, at, num, den, 0).ok_or(SwitchError::Ratio)?;
        *self = Self {
            before: self.now,
            now: next,
        };
        Ok(())
    }

    /// Order `edge` against edge `at` of `grid`, exactly. [`Epoch::TICKS`] is
    /// the grid of the reference itself. `None` when either edge lies before
    /// the history that is kept.
    #[must_use]
    pub fn compare(&self, edge: u64, grid: Epoch, at: u64) -> Option<Ordering> {
        let (ours, our_den) = self.instant(edge)?;
        let (theirs, their_den) = instant(grid, at)?;
        Some((ours * their_den).cmp(&(theirs * our_den)))
    }

    /// The first reference tick at or after `edge`. `None` when `edge` lies
    /// before the history that is kept or its tick does not fit.
    #[must_use]
    pub fn tick_ceiling(&self, edge: u64) -> Option<u64> {
        let (ticks, one) = self.instant(edge)?;
        u64::try_from(ticks.div_ceil(one)).ok()
    }

    /// The first edge at or after edge `at` of `grid`: the start of a cycle.
    /// `None` when the instant lies before the history that is kept or the
    /// edge does not fit.
    #[must_use]
    pub fn first_edge(&self, grid: Epoch, at: u64) -> Option<u64> {
        self.align(grid, at, false)
    }

    /// The first edge strictly after edge `at` of `grid`: the sample of a line.
    /// `None` as in [`Self::first_edge`].
    #[must_use]
    pub fn first_edge_after(&self, grid: Epoch, at: u64) -> Option<u64> {
        self.align(grid, at, true)
    }

    /// The last edge not after edge `at` of `grid` and the first not before it,
    /// for [`Self::switch`]. The earlier one keeps the length that the instant
    /// falls in. The later one keeps a change from coming before the instant.
    /// `None` as in [`Self::first_edge`].
    #[must_use]
    pub fn edges_around(&self, grid: Epoch, at: u64) -> Option<[u64; 2]> {
        let first = self.first_edge(grid, at)?;
        // Only an instant between two edges has an earlier one before it.
        let between = self.compare(first, grid, at)?.is_gt();
        Some([first - u64::from(between), first])
    }

    fn instant(&self, edge: u64) -> Option<(u128, u128)> {
        instant(self.now, edge).or_else(|| instant(self.before, edge))
    }

    fn align(&self, grid: Epoch, at: u64, strict: bool) -> Option<u64> {
        let (at, at_den) = instant(grid, at)?;
        let epoch = [self.now, self.before]
            .into_iter()
            .find(|epoch| at >= u128::from(epoch.ref_origin) * at_den)?;
        // An instant of the earlier epoch lies before the edge of the change,
        // which is an edge of that epoch too, so the result never passes it.
        let since = (at - u128::from(epoch.ref_origin) * at_den) * u128::from(epoch.den);
        let period = u128::from(epoch.num) * at_den;
        let edges = if strict {
            since / period + 1
        } else {
            since.div_ceil(period)
        };
        epoch.edge_origin.checked_add(u64::try_from(edges).ok()?)
    }
}

/// An edge in ticks, as a numerator and a denominator.
fn instant(epoch: Epoch, edge: u64) -> Option<(u128, u128)> {
    (edge >= epoch.edge_origin).then(|| epoch.rational(edge))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SaturnClock, SaturnStandard, SaturnTimebase};

    fn clock(num: u64, den: u64) -> SwitchedClock {
        SwitchedClock::power_on(Epoch::new(0, 0, num, den, 0).unwrap()).unwrap()
    }

    #[test]
    fn sound_and_disc_keep_their_instants_across_switches() {
        for standard in [SaturnStandard::Ntsc, SaturnStandard::Pal] {
            let time = SaturnTimebase::new(standard);
            let periods = [SaturnClock::Dots320, SaturnClock::Dots352]
                .map(|setting| time.system_clock(setting));
            let mut clock = clock(periods[0], 1);
            // The clock by plain addition, and the edges spent in each setting.
            let (mut edge, mut tick, mut spent) = (0, 0, [0; 2]);
            let mut events = [(time.sound_sample(), 0), (time.disc_sector(), 0)];
            for change in 0..600_usize {
                let period = periods[change % 2];
                // Neither a line nor a sound sample, so changes fall anywhere.
                let run = 3_001 + 17 * (change as u64 % 101);
                let end = tick + run * period;
                let mut last = None;
                for (step, count) in &mut events {
                    while *step * *count < end {
                        let at = *step * *count;
                        let seen = Some(edge + (at - tick).div_ceil(period));
                        assert_eq!(clock.first_edge(Epoch::TICKS, at), seen);
                        last = Some((at, seen));
                        *count += 1;
                    }
                }
                edge += run;
                tick = end;
                spent[change % 2] += run;
                clock
                    .switch(edge, (periods[(change + 1) % 2], 1), &[edge])
                    .unwrap();
                assert_eq!(clock.tick_ceiling(edge), Some(tick));
                if let Some((at, seen)) = last {
                    assert_eq!(clock.first_edge(Epoch::TICKS, at), seen);
                }
            }
            assert!(events.iter().all(|&(_, count)| count > 5));
            assert_eq!(tick, spent[0] * periods[0] + spent[1] * periods[1]);
        }
    }

    #[test]
    fn rational_rates_match_a_walk_over_every_edge() {
        // Everything in 1/880 tick, where both rates and the other grid are whole.
        const TICK: u64 = 880;
        const OTHER: u64 = 1_925;
        let other = Epoch::new(0, 0, 35, 16, 0).unwrap();
        let rates = [((567, 176), 2_835), ((16, 5), 2_816)];
        let mut clock = clock(567, 176);
        let (mut rate, mut at, mut changes) = (0, 0_u64, 0);
        for edge in 1..20_000_u64 {
            let next = at + rates[rate].1;
            assert_eq!(clock.tick_ceiling(edge), Some(next.div_ceil(TICK)));
            for (grid, step) in [(Epoch::TICKS, TICK), (other, OTHER)] {
                for n in at / step..=next / step {
                    let order = (at.cmp(&(n * step)), next.cmp(&(n * step)));
                    assert_eq!(clock.compare(edge - 1, grid, n), Some(order.0));
                    assert_eq!(clock.compare(edge, grid, n), Some(order.1));
                    if order.0.is_lt() && order.1.is_ge() {
                        assert_eq!(clock.first_edge(grid, n), Some(edge));
                    }
                    if order.0.is_le() && order.1.is_gt() {
                        assert_eq!(clock.first_edge_after(grid, n), Some(edge));
                    }
                }
            }
            at = next;
            if edge % 11 == 0 {
                let ratio = rates[1 - rate].0;
                let whole = at % TICK == 0;
                assert_eq!(clock.next_whole_tick(edge) == Some(edge), whole);
                let expected = if whole {
                    Ok(())
                } else {
                    Err(SwitchError::OffTick)
                };
                assert_eq!(clock.switch(edge, ratio, &[edge]), expected);
                if whole {
                    rate = 1 - rate;
                    changes += 1;
                }
            }
        }
        assert!(changes > 100);
    }

    #[test]
    fn the_edge_of_a_change_belongs_to_both_lengths() {
        let mut clock = clock(65, 1);
        // Two owners: one has reached edge 10, the other is still at 4.
        clock.switch(10, (61, 1), &[10, 4]).unwrap();
        for (edge, tick) in [(4, 260), (9, 585), (10, 650), (11, 711)] {
            assert_eq!(clock.tick_ceiling(edge), Some(tick));
            assert_eq!(clock.first_edge(Epoch::TICKS, tick), Some(edge));
            assert_eq!(clock.first_edge(Epoch::TICKS, tick + 1), Some(edge + 1));
            assert_eq!(clock.first_edge_after(Epoch::TICKS, tick), Some(edge + 1));
        }
        // A deadline posted earlier as edge 20 comes after ten new periods.
        assert_eq!(clock.tick_ceiling(20), Some(650 + 610));
    }

    #[test]
    fn whatever_is_still_live_holds_the_history() {
        let mut first = clock(2, 1);
        first.switch(10, (3, 1), &[10]).unwrap();

        // The owner has passed the change, and a record of edge 9 is queued.
        let mut clock = first;
        let refused = clock.switch(20, (2, 1), &[20, 9]);
        assert_eq!(refused, Err(SwitchError::HistoryInUse));
        assert_eq!(clock.tick_ceiling(9), Some(18));
        clock.switch(20, (2, 1), &[20]).unwrap();
        assert_eq!(clock.tick_ceiling(9), None);

        // A line changed at tick 19 and is sampled at edge 10, tick 20.
        let mut clock = first;
        let around = clock.edges_around(Epoch::TICKS, 19).unwrap();
        assert_eq!(around, [9, 10]);
        let refused = clock.switch(10, (2, 1), &around);
        assert_eq!(refused, Err(SwitchError::HistoryInUse));
        assert_eq!(clock.first_edge_after(Epoch::TICKS, 19), Some(10));

        // Another device has reached tick 21, inside the period from edge 10.
        let around = clock.edges_around(Epoch::TICKS, 21).unwrap();
        assert_eq!(around, [10, 11]);
        let refused = clock.switch(10, (2, 1), &around);
        assert_eq!(refused, Err(SwitchError::Passed));
        assert_eq!(clock.tick_ceiling(11), Some(23));

        // A change of the line on the edge itself needs no earlier length.
        let around = clock.edges_around(Epoch::TICKS, 20).unwrap();
        assert_eq!(around, [10, 10]);
        clock.switch(10, (2, 1), &around).unwrap();
        assert_eq!(clock.first_edge_after(Epoch::TICKS, 20), Some(11));
        assert_eq!(clock.edges_around(Epoch::TICKS, 19), None);
    }

    #[test]
    fn a_refused_change_leaves_the_clock_alone() {
        let mut clock = clock(567, 176);
        clock.switch(176, (16, 5), &[176, 90]).unwrap();
        let held = clock;
        for (at, ratio, live, error) in [
            (186, (567, 176), [186, 175], SwitchError::HistoryInUse),
            (186, (567, 176), [187, 176], SwitchError::Passed),
            (175, (567, 176), [176, 176], SwitchError::Passed),
            (187, (567, 176), [187, 176], SwitchError::OffTick),
            (186, (0, 1), [186, 176], SwitchError::Ratio),
            (186, (4, 2), [186, 176], SwitchError::Ratio),
            (186, (1 << 31, 1), [186, 176], SwitchError::Ratio),
        ] {
            assert_eq!(clock.switch(at, ratio, &live), Err(error));
            assert_eq!(clock, held);
        }
        assert_eq!(clock.next_whole_tick(187), Some(191));
        assert_eq!(clock.next_whole_tick(175), None);
        clock.switch(191, (567, 176), &[187, 176]).unwrap();
        // Only one earlier length is kept.
        assert_eq!(clock.tick_ceiling(176), Some(567));
        assert_eq!(clock.tick_ceiling(175), None);
        assert_eq!(clock.compare(175, Epoch::TICKS, 567), None);
        assert_eq!(clock.first_edge(Epoch::TICKS, 566), None);
    }

    #[test]
    fn saved_epochs_have_to_meet() {
        let mut clock = clock(567, 176);
        assert_eq!(SwitchedClock::restore(clock.epochs()), Some(clock));
        clock.switch(352, (16, 5), &[352]).unwrap();
        let [before, now] = clock.epochs();
        assert_eq!(SwitchedClock::restore([before, now]), Some(clock));
        let bad = |tick, edge, phase| {
            let now = Epoch::new(tick, edge, 16, 5, phase).unwrap();
            SwitchedClock::restore([before, now])
        };
        assert_eq!(bad(1_134, 352, 0), Some(clock));
        for (tick, edge, phase) in [(1_135, 352, 0), (1_134, 353, 0), (1_134, 352, 1)] {
            assert_eq!(bad(tick, edge, phase), None);
        }
        assert_eq!(SwitchedClock::restore([now, before]), None);
        let phased = Epoch::new(0, 0, 567, 176, 1).unwrap();
        assert_eq!(SwitchedClock::power_on(phased), None);
    }

    #[test]
    fn the_widest_values_neither_overflow_nor_wrap() {
        const TERM: u64 = (1 << 31) - 1;
        let widest = Epoch::new(u64::MAX, 0, TERM, TERM - 1, 0).unwrap();
        let mut clock = SwitchedClock::power_on(widest).unwrap();
        assert_eq!(
            clock.compare(u64::MAX, widest, u64::MAX),
            Some(Ordering::Equal)
        );
        assert_eq!(clock.first_edge(widest, u64::MAX), Some(u64::MAX));
        assert_eq!(clock.first_edge_after(widest, u64::MAX), None);
        assert_eq!(clock.edges_around(widest, u64::MAX), Some([u64::MAX; 2]));
        assert_eq!(clock.tick_ceiling(u64::MAX), None);
        assert_eq!(clock.next_whole_tick(u64::MAX), None);
        let held = clock;
        assert_eq!(
            clock.switch(TERM - 1, (1, 1), &[0]),
            Err(SwitchError::Range)
        );
        assert_eq!(clock, held);
    }
}

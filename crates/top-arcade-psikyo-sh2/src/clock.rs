// SPDX-License-Identifier: MPL-2.0
//! Board ticks, chip clocks and the beam.
//!
//! # Behaviour and quirks
//! 1. The SH-2 and the YMF278B share one input of half the crystal. Clock n
//!    of both falls on tick n × `ticks_per_clock`, counted from power-on.
//!    Reset does not restart the count.
//! 2. The CPU core divides its clock in seven local ticks. The grid is seven
//!    times half the crystal, 200,454,450 Hz, and one local tick is one
//!    board tick. Half of 57,272,727 Hz is not a whole number, so that grid
//!    is twice as fine and a local tick is two board ticks.
//! 3. The YMF278B completes native sample n at clock 768 × n and FM update n
//!    at 684 × n, both for n ≥ 1. Single-source \[1].
//! 4. The beam counts line starts from power-on, which is the entry to
//!    vertical blank. The blank lines come first and the visible ones
//!    follow. Start n is the first tick at or after its exact time. Each one
//!    is rounded on its own, so the error never adds up.
//! 5. The visible dots of a line come first, from its start on, at the dot
//!    rate of the profile. Real blanking is unknown (U-6500).
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §§1, 5.
//! - `docs/research/psikyo-sh2/plan.md` §3, grid and rounding.

use crate::Raster;
use top_time::{ClockRatio, SH2_TICKS};

/// Input clocks per FM update of the YMF278B.
pub const FM_CLOCKS: u64 = top_ymf278b::FM_CLOCKS;
/// Input clocks per native output sample of the YMF278B.
pub const SAMPLE_CLOCKS: u64 = top_ymf278b::FRAME_CLOCKS;

/// Local ticks of the CPU core per clock.
pub(crate) const LOCAL: u64 = SH2_TICKS as u64;

/// Conversions of one profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Clock {
    grid_hz: u64,
    /// Board ticks per local tick of the CPU core: 1 or 2.
    scale: u64,
}

impl Clock {
    #[must_use]
    pub const fn new(raster: Raster) -> Self {
        let crystal = raster.crystal_hz() as u64;
        // An odd crystal has no whole half rate.
        let scale = 1 + crystal % 2;
        Self {
            grid_hz: crystal * scale / 2 * LOCAL,
            scale,
        }
    }

    /// Board ticks per second, the clock that the driver declares.
    #[must_use]
    pub const fn grid(self) -> ClockRatio {
        ClockRatio::new(self.grid_hz, 1)
    }

    /// Board ticks per clock of the SH-2 and of the YMF278B.
    #[must_use]
    pub const fn ticks_per_clock(self) -> u64 {
        LOCAL * self.scale
    }

    #[must_use]
    pub const fn tick_of_clock(self, clock: u64) -> u64 {
        clock * self.ticks_per_clock()
    }

    /// First clock at or after a tick.
    #[must_use]
    pub const fn clock_from(self, tick: u64) -> u64 {
        tick.div_ceil(self.ticks_per_clock())
    }

    /// Last clock whose events a cut at `tick` has processed, if any.
    #[must_use]
    pub const fn clock_before(self, tick: u64) -> Option<u64> {
        match tick.checked_sub(1) {
            Some(last) => Some(last / self.ticks_per_clock()),
            None => None,
        }
    }

    /// Time of the CPU core (`ProcessorTime`) at a board tick.
    #[must_use]
    pub const fn local_from(self, tick: u64) -> u64 {
        tick.div_ceil(self.scale)
    }

    #[must_use]
    pub const fn tick_of_local(self, local: u64) -> u64 {
        local * self.scale
    }
}

/// Line starts of a raster on the board grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beam {
    /// A line lasts exactly `span / rate` ticks.
    span: u128,
    rate: u128,
    lines: u64,
    blank: u64,
    dots: u128,
}

impl Beam {
    #[must_use]
    pub const fn new(raster: Raster) -> Self {
        let refresh = raster.refresh();
        let lines = raster.lines();
        Self {
            span: Clock::new(raster).grid_hz as u128 * refresh.denominator.get() as u128,
            rate: refresh.numerator.get() as u128 * lines as u128,
            lines: lines as u64,
            blank: (lines - raster.visible_lines()) as u64,
            dots: raster.line_dots() as u128,
        }
    }

    /// Tick of line start `n`. Saturates at the end of the grid.
    #[must_use]
    pub fn start(self, n: u64) -> u64 {
        let tick = (u128::from(n) * self.span).div_ceil(self.rate);
        u64::try_from(tick).unwrap_or(u64::MAX)
    }

    /// Number of line starts before `tick`, which is also the first start
    /// that a cut at `tick` leaves pending.
    #[must_use]
    pub fn pending(self, tick: u64) -> u64 {
        let Some(last) = tick.checked_sub(1) else {
            return 0;
        };
        let starts = u128::from(last) * self.rate / self.span + 1;
        u64::try_from(starts).unwrap_or(u64::MAX)
    }

    /// Whether start `n` enters vertical blank. Power-on is inside blank
    /// already.
    #[must_use]
    pub const fn enters_blank(self, n: u64) -> bool {
        n != 0 && n % self.lines == 0
    }

    /// Dots of a line that start less than `elapsed` ticks after the line.
    #[must_use]
    pub fn dots(self, elapsed: u64) -> u64 {
        let dots = (u128::from(elapsed) * self.rate * self.dots).div_ceil(self.span);
        u64::try_from(dots).unwrap_or(u64::MAX)
    }

    /// Visible row that start `n` opens.
    #[must_use]
    pub const fn row(self, n: u64) -> Option<u16> {
        match (n % self.lines).checked_sub(self.blank) {
            // A field has at most 262 lines.
            #[allow(clippy::cast_possible_truncation)]
            Some(row) => Some(row as u16),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_hold_whole_clocks_of_both_crystals() {
        let nominal = Clock::new(Raster::Single224);
        assert_eq!(nominal.grid().numerator.get(), 200_454_450);
        assert_eq!(nominal.ticks_per_clock(), 7);
        assert_eq!(
            nominal.grid().numerator.get() / nominal.ticks_per_clock(),
            28_636_350
        );
        let fine = Clock::new(Raster::Single240);
        assert_eq!(fine.grid().numerator.get(), 400_909_089);
        assert_eq!(fine.ticks_per_clock(), 14);
        // Twice 28,636,363.5 Hz.
        assert_eq!(fine.grid().numerator.get() * 2 / 14, 57_272_727);
    }

    #[test]
    fn conversions_keep_the_side_of_a_cut() {
        for raster in [Raster::Single224, Raster::Single240] {
            let clock = Clock::new(raster);
            let period = clock.ticks_per_clock();
            assert_eq!(clock.clock_before(0), None);
            assert_eq!(clock.clock_before(1), Some(0));
            assert_eq!(clock.clock_before(period), Some(0));
            assert_eq!(clock.clock_before(period + 1), Some(1));
            assert_eq!(clock.clock_from(period), 1);
            assert_eq!(clock.clock_from(period + 1), 2);
            for n in [0, 1, 683, 768, 28_636_350] {
                let tick = clock.tick_of_clock(n);
                assert_eq!(clock.clock_from(tick), n);
                assert_eq!(clock.local_from(tick), n * 7);
                assert_eq!(clock.tick_of_local(n * 7), tick);
            }
        }
    }

    #[test]
    fn native_audio_rates_stay_in_phase() {
        assert_eq!(192 * FM_CLOCKS, 171 * SAMPLE_CLOCKS);
    }

    #[test]
    fn a_60_hz_field_starts_with_blank_and_ends_on_the_exact_edge() {
        let beam = Beam::new(Raster::Single224);
        assert_eq!(beam.start(0), 0);
        assert!(!beam.enters_blank(0));
        assert_eq!(beam.row(0), None);
        assert_eq!(beam.row(31), None);
        assert_eq!(beam.row(32), Some(0));
        assert_eq!(beam.row(255), Some(223));
        assert!(beam.enters_blank(256));
        // 3,340,907.5 ticks per field.
        assert_eq!(beam.start(256), 3_340_908);
        assert_eq!(beam.start(512), 6_681_815);
        assert_eq!(beam.start(60 * 256), 200_454_450);
        assert_eq!(beam.start(60 * 256 * 1000), 200_454_450_000);
    }

    #[test]
    fn dots_divide_a_line() {
        // 200,454,450 / 7,864,320 is 25.49 ticks per dot.
        let beam = Beam::new(Raster::Single224);
        assert_eq!(
            [0, 1, 25, 26, 50, 51].map(|t| beam.dots(t)),
            [0, 1, 1, 2, 2, 3]
        );
        assert_eq!(beam.dots(beam.start(1) - 1), 512);
        // Eight crystal periods per dot.
        let beam = Beam::new(Raster::Single240);
        assert_eq!([56, 57, 112, 113].map(|t| beam.dots(t)), [1, 2, 2, 3]);
        assert_eq!(beam.dots(beam.start(1)), 443);
    }

    #[test]
    fn a_tgm_field_lasts_464264_clocks() {
        let clock = Clock::new(Raster::Single240);
        let beam = Beam::new(Raster::Single240);
        for field in [1, 2, 999, 1_000_000] {
            assert_eq!(
                beam.start(field * 262),
                clock.tick_of_clock(field * 464_264)
            );
        }
        assert_eq!(beam.row(21), None);
        assert_eq!(beam.row(22), Some(0));
        assert_eq!(beam.row(261), Some(239));
    }

    #[test]
    fn a_cut_on_a_start_leaves_it_pending() {
        for raster in [
            Raster::Single224,
            Raster::Single240,
            Raster::Dual224,
            Raster::Dual240,
        ] {
            let beam = Beam::new(raster);
            assert_eq!(beam.pending(0), 0);
            for n in (1..2000).chain([1 << 32, (1 << 32) + 1]) {
                let at = beam.start(n);
                assert!(at > beam.start(n - 1));
                assert_eq!(beam.pending(at), n, "{raster:?} {n}");
                assert_eq!(beam.pending(at + 1), n + 1, "{raster:?} {n}");
                assert_eq!(beam.pending(at - 1), n, "{raster:?} {n}");
            }
        }
    }
}

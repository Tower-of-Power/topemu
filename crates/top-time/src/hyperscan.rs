// SPDX-License-Identifier: MPL-2.0
//! Mattel `HyperScan` (SPG290A) board clock grid (ADR-0083 §2), timebase
//! revision 1.
//!
//! One integer grid carries exact periods for the 27 MHz reference, nominal
//! video PLL CPU clocks (54/108/162 MHz), audio PLL rates (67.7376/33.8688
//! MHz), 1x/2x/4x/8x CD sectors, 44.1 kHz CD-DA pairs, canonical 48 kHz
//! stereo pairs, and nominal NTSC/PAL television fields. Clocks off the
//! integer grid (such as the 32,768 Hz slow oscillator and nonintegral PLL
//! selections) keep exact fractional phase remainders in the chip state.

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// Single board timeline for the Mattel `HyperScan` K4386.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HyperScanTimebase;

impl HyperScanTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::HyperScan;
    /// A changed ratio is a new revision and a new behaviour epoch.
    pub const REVISION: u16 = 1;
    pub const TICKS_PER_SECOND: u64 = 127_008_000_000;
    /// One 27 MHz reference clock edge (`4,704` ticks).
    pub const REFERENCE_CLOCK: u64 = 4_704;
    /// Nominal 108 MHz CPU clock period (`1,176` ticks).
    pub const CPU_108MHZ: u64 = 1_176;
    /// One 1x CD sector at 75 Hz (`1,693,440,000` ticks).
    pub const CD_SECTOR_1X: u64 = Self::TICKS_PER_SECOND / 75;
    /// One 44.1 kHz CD-DA stereo sample pair (`2,880,000` ticks).
    pub const CDDA_SAMPLE: u64 = Self::TICKS_PER_SECOND / 44_100;
    /// One canonical 48 kHz host stereo sample pair (`2,646,000` ticks).
    pub const HOST_SAMPLE: u64 = Self::TICKS_PER_SECOND / 48_000;
    /// Nominal NTSC television line (`1,716` reference clocks = `8,072,064` ticks).
    pub const NTSC_LINE: u64 = 1_716 * Self::REFERENCE_CLOCK;
    /// Nominal PAL television line (`1,728` reference clocks = `8,128,512` ticks).
    pub const PAL_LINE: u64 = 1_728 * Self::REFERENCE_CLOCK;
    /// Nominal NTSC field (`262.5` lines = `2,118,916,800` ticks).
    pub const NTSC_FIELD: u64 = 525 * Self::NTSC_LINE / 2;
    /// Nominal PAL field (`312.5` lines = `2,540,160,000` ticks).
    pub const PAL_FIELD: u64 = 625 * Self::PAL_LINE / 2;
    /// Exclusive end of live time. One second of headroom below `u64::MAX`
    /// prevents overflow on any bounded step.
    pub const HORIZON: u64 = u64::MAX - Self::TICKS_PER_SECOND;

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < Self::HORIZON
    }

    /// Check both ordered, live endpoints at shared ingress.
    #[must_use]
    pub fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        (self.is_live(from) && self.is_live(target) && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }

    /// Compute a live deadline. The caller maps horizon exhaustion to its stop type.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        match from.edge.checked_add(delta) {
            Some(edge) if edge < Self::HORIZON => Some(Time::hyperscan(edge)),
            _ => None,
        }
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at)
                && clock.domain == Self::REFERENCE_DOMAIN
                && clock.phase < clock.period.get()
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for HyperScanTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(self.is_live(a) && self.is_live(b));
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, time: Time) -> u64 {
        assert!(self.is_live(time));
        time.edge
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: HyperScanTimebase = HyperScanTimebase;

    #[test]
    fn grid_matches_adr_0083_table() {
        for (ticks, hertz) in [
            (HyperScanTimebase::REFERENCE_CLOCK, 27_000_000),
            (2_352, 54_000_000),
            (HyperScanTimebase::CPU_108MHZ, 108_000_000),
            (784, 162_000_000),
            (1_875, 67_737_600),
            (3_750, 33_868_800),
            (HyperScanTimebase::CD_SECTOR_1X, 75),
            (HyperScanTimebase::CD_SECTOR_1X / 2, 150),
            (HyperScanTimebase::CD_SECTOR_1X / 4, 300),
            (HyperScanTimebase::CD_SECTOR_1X / 8, 600),
            (HyperScanTimebase::CDDA_SAMPLE, 44_100),
            (HyperScanTimebase::HOST_SAMPLE, 48_000),
        ] {
            assert_eq!(
                ticks * hertz,
                HyperScanTimebase::TICKS_PER_SECOND,
                "{hertz} Hz"
            );
        }
        assert_eq!(HyperScanTimebase::CD_SECTOR_1X, 1_693_440_000);
        assert_eq!(HyperScanTimebase::CDDA_SAMPLE, 2_880_000);
        assert_eq!(HyperScanTimebase::HOST_SAMPLE, 2_646_000);
        assert_eq!(HyperScanTimebase::NTSC_FIELD, 2_118_916_800);
        assert_eq!(HyperScanTimebase::PAL_FIELD, 2_540_160_000);
        // Worked check: 1 2x CD sector == 320 canonical 48 kHz pairs.
        assert_eq!(
            HyperScanTimebase::CD_SECTOR_1X / 2,
            320 * HyperScanTimebase::HOST_SAMPLE
        );
        let hours = HyperScanTimebase::HORIZON / HyperScanTimebase::TICKS_PER_SECOND / 3_600;
        assert!(hours > 40_000);
        assert_eq!(DomainId::HyperScan as u8, 29);
    }

    #[test]
    fn bounds_bind_the_domain_and_the_order() {
        let at = Time::hyperscan(4);
        assert_eq!(GRID.reference_bounds(at, at), Some((4, 4)));
        assert_eq!(GRID.reference_bounds(at, Time::hyperscan(3)), None);
        assert_eq!(GRID.reference_bounds(Time::md(4), at), None);
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        let last = Time::hyperscan(HyperScanTimebase::HORIZON - 1);
        assert!(GRID.is_live(last));
        assert_eq!(GRID.checked_deadline(last, 0), Some(last));
        assert_eq!(GRID.checked_deadline(last, 1), None);
        assert_eq!(GRID.checked_deadline(last, u64::MAX), None);
        assert_eq!(
            GRID.checked_deadline(Time::hyperscan(HyperScanTimebase::HORIZON), 0),
            None
        );
        assert_eq!(GRID.checked_deadline(Time::md(4), 6), None);
        assert_eq!(
            GRID.checked_deadline(Time::hyperscan(4), 6),
            Some(Time::hyperscan(10))
        );
    }
}

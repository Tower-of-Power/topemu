// SPDX-License-Identifier: MPL-2.0
//! Native GBA reference grid and oscillator coordinates (ADR-0034).

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, ForeignDomain, Time, Timebase, align_local};

/// Exclusive endpoint on the native GBA reference grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct GbaCut(u64);

impl GbaCut {
    /// Every reference edge is a valid cut, including the terminal endpoint.
    #[must_use]
    pub const fn new(edge: u64) -> Self {
        Self(edge)
    }

    #[must_use]
    pub const fn edge(self) -> u64 {
        self.0
    }
}

/// A timestamp from a different domain was supplied as a GBA cut.
pub type CutError = ForeignDomain;

impl TryFrom<Time> for GbaCut {
    type Error = CutError;

    fn try_from(time: Time) -> Result<Self, Self::Error> {
        time.edge_on(DomainId::Gba).map(Self)
    }
}

impl From<GbaCut> for Time {
    fn from(cut: GbaCut) -> Self {
        Self::gba(cut.0)
    }
}

/// Oscillator cycles since power-on, excluding time spent in STOP.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MasterCycle(pub u64);

impl MasterCycle {
    #[must_use]
    pub const fn checked_add(self, cycles: u64) -> Option<Self> {
        match self.0.checked_add(cycles) {
            Some(cycle) => Some(Self(cycle)),
            None => None,
        }
    }

    /// Project a cycle from the saved reference origin of oscillator cycle zero.
    /// Rejects overflow and the terminal endpoint, which has no device phase.
    #[must_use]
    pub const fn to_cut(self, origin: GbaCut) -> Option<GbaCut> {
        let Some(delta) = self.0.checked_mul(GbaTimebase::MASTER_CYCLE) else {
            return None;
        };
        match origin.0.checked_add(delta) {
            Some(edge) if edge < GbaTimebase::HORIZON => Some(GbaCut(edge)),
            _ => None,
        }
    }

    /// Recover the oscillator cycle at or before a reference cut.
    #[must_use]
    pub const fn from_cut_floor(cut: GbaCut, origin: GbaCut) -> Option<Self> {
        if origin.0 == GbaTimebase::HORIZON {
            return None;
        }
        let edge = if cut.0 == GbaTimebase::HORIZON {
            GbaTimebase::HORIZON - 1
        } else {
            cut.0
        };
        match edge.checked_sub(origin.0) {
            Some(delta) => Some(Self(delta / GbaTimebase::MASTER_CYCLE)),
            None => None,
        }
    }

    /// Recover a cycle only when the cut is on a live oscillator edge.
    #[must_use]
    pub fn from_cut_exact(cut: GbaCut, origin: GbaCut) -> Option<Self> {
        let cycle = Self::from_cut_floor(cut, origin)?;
        (cycle.to_cut(origin) == Some(cut)).then_some(cycle)
    }
}

/// Single-domain grid with exact oscillator and 48 kHz sample periods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaTimebase;

impl GbaTimebase {
    pub const TICKS_PER_SECOND: u64 = 6_291_456_000;
    pub const MASTER_CYCLE: u64 = 375;
    pub const PSG_TICK: u64 = 3_000;
    pub const AUDIO_SAMPLE: u64 = 131_072;
    pub const HORIZON: u64 = u64::MAX;

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, DomainId::Gba) && time.edge < Self::HORIZON
    }

    /// Checked half-open interval. The terminal edge may end the interval.
    #[must_use]
    pub const fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        if matches!(from.domain, DomainId::Gba)
            && matches!(target.domain, DomainId::Gba)
            && from.edge <= target.edge
        {
            Some((from.edge, target.edge))
        } else {
            None
        }
    }

    /// A live device deadline, rejecting foreign tags and the terminal edge.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        match from.edge.checked_add(delta) {
            Some(edge) if edge < Self::HORIZON => Some(Time::gba(edge)),
            _ => None,
        }
    }

    /// Exclusive cut that includes the effect at a live reference edge.
    #[must_use]
    pub const fn strict_successor(self, at: Time) -> Option<Time> {
        if self.is_live(at) {
            Some(Time::gba(at.edge + 1))
        } else {
            None
        }
    }

    fn align(clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            matches!(at.domain, DomainId::Gba)
                && clock.domain == DomainId::Gba
                && clock.phase < clock.period.get(),
            "timestamp or clock outside the GBA grid"
        );
        // The terminal cut has no clock phase. Alignment returns the horizon.
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for GbaTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(a.domain == DomainId::Gba && b.domain == DomainId::Gba);
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        Self::align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        Self::align(clock, at, true)
    }

    fn to_ref_floor(&self, time: Time) -> u64 {
        assert_eq!(time.domain, DomainId::Gba);
        time.edge
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_sample_cut_is_between_master_cycles() {
        let origin = GbaCut::new(0);
        let sample = GbaCut::try_from(Time::gba(131_072)).unwrap();
        assert_eq!(Time::from(sample), Time::gba(GbaTimebase::AUDIO_SAMPLE));
        assert_eq!(
            MasterCycle::from_cut_floor(sample, origin),
            Some(MasterCycle(349))
        );
        assert_eq!(MasterCycle::from_cut_exact(sample, origin), None);
        assert_eq!(MasterCycle(349).to_cut(origin), Some(GbaCut::new(130_875)));
        assert_eq!(MasterCycle(350).to_cut(origin), Some(GbaCut::new(131_250)));
    }

    #[test]
    fn oscillator_projection_checks_origin_and_horizon() {
        let origin = GbaCut::new(101);
        assert_eq!(MasterCycle(2).to_cut(origin), Some(GbaCut::new(851)));
        assert_eq!(
            MasterCycle::from_cut_exact(GbaCut::new(851), origin),
            Some(MasterCycle(2))
        );
        assert_eq!(MasterCycle::from_cut_floor(GbaCut::new(100), origin), None);
        assert_eq!(MasterCycle(u64::MAX).to_cut(origin), None);
        assert_eq!(MasterCycle(1).to_cut(GbaCut::new(u64::MAX - 375)), None);
        assert_eq!(MasterCycle(1).to_cut(GbaCut::new(u64::MAX - 374)), None);
        assert_eq!(
            MasterCycle::from_cut_floor(GbaCut::new(u64::MAX), GbaCut::new(u64::MAX - 375)),
            Some(MasterCycle(0))
        );
    }

    #[test]
    fn checked_bounds_reject_foreign_tags_and_allow_terminal_cut() {
        let foreign = Time::gb(0);
        let native = Time::gba(4);
        let terminal = Time::gba(u64::MAX);
        assert_eq!(DomainId::Gba as u8, 14);
        assert_eq!(
            GbaCut::try_from(foreign),
            Err(CutError {
                expected: DomainId::Gba,
                found: DomainId::Gb
            })
        );
        assert_eq!(GbaTimebase.reference_bounds(foreign, native), None);
        assert_eq!(GbaTimebase.reference_bounds(native, foreign), None);
        assert_eq!(GbaTimebase.reference_bounds(native, Time::gba(3)), None);
        assert_eq!(
            GbaTimebase.reference_bounds(native, terminal),
            Some((4, u64::MAX))
        );
        assert!(!GbaTimebase.is_live(terminal));
        assert_eq!(
            GbaTimebase.checked_deadline(Time::gba(u64::MAX - 1), 1),
            None
        );
        assert_eq!(
            GbaTimebase.strict_successor(Time::gba(u64::MAX - 1)),
            Some(terminal)
        );
    }
}

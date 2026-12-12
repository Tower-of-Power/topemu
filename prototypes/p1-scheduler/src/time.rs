// SPDX-License-Identifier: MPL-2.0
//! Two timebases behind [`Timebase`].
//!
//! * **Fable** — one integer timeline. Tick = 1/(3×MCLK). A Mega CD edge is
//!   placed on that grid by the exact rational 567/44 with the fractional
//!   part discarded (floor). Edges that fall inside the same tick compare
//!   equal and the scheduler's master-id tie-break orders them.
//! * **Astra** — each domain keeps its own integer edge count. Cross-domain
//!   order is an exact `u128` cross-product. Origins rebase by a common
//!   multiple (`567 k` ticks and `44 k` sub-edges) so the products stay
//!   equivalent. A deadline is never rounded down onto the tick grid.
//!
//! Same-domain order is an integer compare in both. MD masters store Fable
//! ticks, so the MD crystal does not need a second representation.

use crate::ids::Domain;
use crate::tables::{SUB_CYCLE_DEN, SUB_CYCLE_NUM};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimebaseKind {
    Fable,
    Astra,
}

impl TimebaseKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fable => "fable",
            Self::Astra => "astra",
        }
    }
}

/// A domain-local edge. MD edges are ticks. CD edges are sub-CPU cycles.
/// Ordering is **not** `Ord`: it depends on the timebase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimePoint {
    pub domain: Domain,
    pub edge: u64,
}

impl TimePoint {
    pub fn md(edge: u64) -> Self {
        Self {
            domain: Domain::Md,
            edge,
        }
    }

    pub fn cd(edge: u64) -> Self {
        Self {
            domain: Domain::Cd,
            edge,
        }
    }
}

pub trait Timebase {
    fn kind(&self) -> TimebaseKind;
    fn cmp(&self, a: TimePoint, b: TimePoint) -> Ordering;
    fn align(&self, phase: u64, quantum: u64, domain: Domain, target: TimePoint) -> TimePoint;
    fn add_clocks(&self, t: TimePoint, clocks: u64, clock_ticks: u64) -> TimePoint;
    fn add_edges(&self, t: TimePoint, extra: u64) -> TimePoint;
    fn md_tick_floor(&self, t: TimePoint) -> u64;
    /// Apply a coincident-origin rebase if the slack allows it.
    /// Returns the number of coincidence periods consumed (0 if none).
    fn maybe_rebase(&mut self, min_md: u64, min_cd: Option<u64>, threshold: u64) -> u64;
    fn origins(&self) -> (u64, u64);
    fn set_origins(&mut self, md: u64, cd: u64);
    fn cd_phase(&self) -> u64;
    fn rebase_count(&self) -> u64;

    fn later(&self, a: TimePoint, b: TimePoint) -> TimePoint {
        if self.cmp(a, b) == Ordering::Less {
            b
        } else {
            a
        }
    }
}

/// First grid edge `phase + n·quantum` at or after `target` (same edge unit).
///
/// Quanta used by the placeholder tables are matched explicitly so the
/// division becomes a multiply. Other quanta keep the general division.
#[inline(always)]
pub fn align_grid(phase: u64, quantum: u64, target: u64) -> u64 {
    if target <= phase {
        return phase;
    }
    let delta = target - phase;
    match quantum {
        0 => target,
        1 => align_const::<1>(phase, target),
        7 => align_const::<7>(phase, target),
        21 => align_const::<21>(phase, target),
        45 => align_const::<45>(phase, target),
        q => {
            let steps = (delta + q - 1) / q;
            phase + steps * q
        }
    }
}

/// [`align_grid`] for a quantum the compiler can see.
///
/// `Q == 0` or `Q == 1` is the identity past `phase`. Any other `Q` uses a
/// multiply-high reciprocal instead of a variable `div`.
#[inline(always)]
pub fn align_const<const Q: u64>(phase: u64, target: u64) -> u64 {
    if target <= phase {
        return phase;
    }
    if Q <= 1 {
        return target;
    }
    let steps = (target - phase + (Q - 1)) / Q;
    phase + steps * Q
}

/// Smallest sub-edge whose exact time is at or after an MD tick.
/// `floor(x) >= tick` iff `x >= tick`, so Fable and Astra share this.
pub fn earliest_cd_edge(cd_phase: u64, tick: u64) -> u64 {
    if tick <= cd_phase {
        return 0;
    }
    let num = (tick - cd_phase) as u128 * SUB_CYCLE_DEN as u128;
    ((num + SUB_CYCLE_NUM as u128 - 1) / SUB_CYCLE_NUM as u128) as u64
}

#[inline(always)]
pub(crate) fn add_clocks_generic(t: TimePoint, clocks: u64, clock_ticks: u64) -> TimePoint {
    match t.domain {
        Domain::Md => TimePoint::md(t.edge + clocks * clock_ticks),
        // CD edges are already sub-CPU cycles. `clocks` is the cycle count.
        Domain::Cd => TimePoint::cd(t.edge + clocks),
    }
}

#[inline(always)]
pub(crate) fn fable_cd_tick(cd_phase: u64, edge: u64) -> u64 {
    let ticks = cd_phase as u128 + (edge as u128 * SUB_CYCLE_NUM as u128) / SUB_CYCLE_DEN as u128;
    u64::try_from(ticks).expect("fable tick fits u64 in this prototype")
}

#[derive(Clone, Debug)]
pub struct FableClock {
    cd_phase_ticks: u64,
}

impl FableClock {
    pub fn new(cd_phase_ticks: u64) -> Self {
        Self { cd_phase_ticks }
    }
}

impl Timebase for FableClock {
    #[inline(always)]
    fn kind(&self) -> TimebaseKind {
        TimebaseKind::Fable
    }

    #[inline(always)]
    fn cmp(&self, a: TimePoint, b: TimePoint) -> Ordering {
        self.md_tick_floor(a).cmp(&self.md_tick_floor(b))
    }

    #[inline(always)]
    fn align(&self, phase: u64, quantum: u64, domain: Domain, target: TimePoint) -> TimePoint {
        match domain {
            Domain::Md => {
                let tick = self.md_tick_floor(target);
                TimePoint::md(align_grid(phase, quantum, tick))
            }
            Domain::Cd => {
                let edge = match target.domain {
                    Domain::Cd => target.edge,
                    Domain::Md => earliest_cd_edge(self.cd_phase_ticks, target.edge),
                };
                TimePoint::cd(align_grid(phase, quantum, edge))
            }
        }
    }

    fn add_clocks(&self, t: TimePoint, clocks: u64, clock_ticks: u64) -> TimePoint {
        add_clocks_generic(t, clocks, clock_ticks)
    }

    fn add_edges(&self, t: TimePoint, extra: u64) -> TimePoint {
        TimePoint {
            domain: t.domain,
            edge: t.edge + extra,
        }
    }

    fn md_tick_floor(&self, t: TimePoint) -> u64 {
        match t.domain {
            Domain::Md => t.edge,
            Domain::Cd => fable_cd_tick(self.cd_phase_ticks, t.edge),
        }
    }

    fn maybe_rebase(&mut self, _: u64, _: Option<u64>, _: u64) -> u64 {
        0
    }

    fn origins(&self) -> (u64, u64) {
        (0, 0)
    }

    fn set_origins(&mut self, _: u64, _: u64) {}

    fn cd_phase(&self) -> u64 {
        self.cd_phase_ticks
    }

    fn rebase_count(&self) -> u64 {
        0
    }
}

#[derive(Clone, Debug)]
pub struct AstraClock {
    cd_phase_ticks: u64,
    md_origin: u64,
    cd_origin: u64,
    rebases: u64,
}

impl AstraClock {
    pub fn new(cd_phase_ticks: u64) -> Self {
        Self {
            cd_phase_ticks,
            md_origin: 0,
            cd_origin: 0,
            rebases: 0,
        }
    }

    pub(crate) fn set_rebase_count(&mut self, n: u64) {
        self.rebases = n;
    }

    #[inline(always)]
    fn weight(&self, t: TimePoint) -> u128 {
        match t.domain {
            Domain::Md => {
                let edge = t
                    .edge
                    .checked_sub(self.md_origin)
                    .expect("md edge behind rebase origin");
                edge as u128 * SUB_CYCLE_DEN as u128
            }
            Domain::Cd => {
                let edge = t
                    .edge
                    .checked_sub(self.cd_origin)
                    .expect("cd edge behind rebase origin");
                edge as u128 * SUB_CYCLE_NUM as u128
                    + self.cd_phase_ticks as u128 * SUB_CYCLE_DEN as u128
            }
        }
    }

    /// Smallest absolute MD tick at or after this CD edge. Rounds **up**.
    fn md_tick_ceil_for_cd(&self, edge: u64) -> u64 {
        assert!(edge >= self.cd_origin, "cd edge behind rebase origin");
        let rhs = (edge - self.cd_origin) as u128 * SUB_CYCLE_NUM as u128
            + self.cd_phase_ticks as u128 * SUB_CYCLE_DEN as u128;
        let steps = (rhs + SUB_CYCLE_DEN as u128 - 1) / SUB_CYCLE_DEN as u128;
        self.md_origin + u64::try_from(steps).expect("tick fits u64")
    }
}

impl Timebase for AstraClock {
    fn kind(&self) -> TimebaseKind {
        TimebaseKind::Astra
    }

    #[inline(always)]
    fn cmp(&self, a: TimePoint, b: TimePoint) -> Ordering {
        if a.domain == b.domain {
            return a.edge.cmp(&b.edge);
        }
        self.weight(a).cmp(&self.weight(b))
    }

    #[inline(always)]
    fn align(&self, phase: u64, quantum: u64, domain: Domain, target: TimePoint) -> TimePoint {
        match domain {
            Domain::Md => {
                let tick = match target.domain {
                    Domain::Md => target.edge,
                    Domain::Cd => self.md_tick_ceil_for_cd(target.edge),
                };
                TimePoint::md(align_grid(phase, quantum, tick))
            }
            Domain::Cd => {
                let edge = match target.domain {
                    Domain::Cd => target.edge,
                    Domain::Md => earliest_cd_edge(self.cd_phase_ticks, target.edge),
                };
                TimePoint::cd(align_grid(phase, quantum, edge))
            }
        }
    }

    fn add_clocks(&self, t: TimePoint, clocks: u64, clock_ticks: u64) -> TimePoint {
        add_clocks_generic(t, clocks, clock_ticks)
    }

    fn add_edges(&self, t: TimePoint, extra: u64) -> TimePoint {
        TimePoint {
            domain: t.domain,
            edge: t.edge + extra,
        }
    }

    fn md_tick_floor(&self, t: TimePoint) -> u64 {
        match t.domain {
            Domain::Md => t.edge,
            Domain::Cd => fable_cd_tick(self.cd_phase_ticks, t.edge),
        }
    }

    fn maybe_rebase(&mut self, min_md: u64, min_cd: Option<u64>, threshold: u64) -> u64 {
        if threshold == u64::MAX {
            return 0;
        }
        let slack_md = min_md.saturating_sub(self.md_origin);
        if slack_md < threshold {
            return 0;
        }
        let k_md = slack_md / SUB_CYCLE_NUM;
        let k = match min_cd {
            None => k_md,
            Some(edge) => {
                let slack_cd = edge.saturating_sub(self.cd_origin);
                k_md.min(slack_cd / SUB_CYCLE_DEN)
            }
        };
        if k == 0 {
            return 0;
        }
        self.md_origin += SUB_CYCLE_NUM * k;
        self.cd_origin += SUB_CYCLE_DEN * k;
        self.rebases += 1;
        k
    }

    fn origins(&self) -> (u64, u64) {
        (self.md_origin, self.cd_origin)
    }

    fn set_origins(&mut self, md: u64, cd: u64) {
        self.md_origin = md;
        self.cd_origin = cd;
    }

    fn cd_phase(&self) -> u64 {
        self.cd_phase_ticks
    }

    fn rebase_count(&self) -> u64 {
        self.rebases
    }
}

/// Owned clock. Methods forward to the [`Timebase`] impl so the hot path is
/// an enum match, not a vtable. The trait is what the two designs implement.
#[derive(Clone, Debug)]
pub enum Clock {
    Fable(FableClock),
    Astra(AstraClock),
}

impl Clock {
    pub fn new(kind: TimebaseKind, cd_phase_ticks: u64) -> Self {
        match kind {
            TimebaseKind::Fable => Self::Fable(FableClock::new(cd_phase_ticks)),
            TimebaseKind::Astra => Self::Astra(AstraClock::new(cd_phase_ticks)),
        }
    }

    pub fn kind(&self) -> TimebaseKind {
        self.as_tb().kind()
    }

    pub fn as_tb(&self) -> &dyn Timebase {
        match self {
            Self::Fable(c) => c,
            Self::Astra(c) => c,
        }
    }

    pub fn as_tb_mut(&mut self) -> &mut dyn Timebase {
        match self {
            Self::Fable(c) => c,
            Self::Astra(c) => c,
        }
    }

    #[inline(always)]
    pub fn cd_phase_ticks(&self) -> u64 {
        match self {
            Self::Fable(c) => c.cd_phase_ticks,
            Self::Astra(c) => c.cd_phase_ticks,
        }
    }

    /// Same-domain order is an integer edge compare for both timebases.
    /// Fable's tick floor is strictly increasing in a sub-edge (the 567/44
    /// step is 12 or 13), so edge order and tick order agree inside one domain.
    #[inline(never)]
    fn cmp_cross(&self, a: TimePoint, b: TimePoint) -> Ordering {
        match self {
            Self::Fable(c) => Timebase::cmp(c, a, b),
            Self::Astra(c) => Timebase::cmp(c, a, b),
        }
    }

    #[inline(never)]
    fn align_cross(
        &self,
        phase: u64,
        quantum: u64,
        domain: Domain,
        target: TimePoint,
    ) -> TimePoint {
        match self {
            Self::Fable(c) => Timebase::align(c, phase, quantum, domain, target),
            Self::Astra(c) => Timebase::align(c, phase, quantum, domain, target),
        }
    }

    #[inline(always)]
    pub fn cmp_points(&self, a: TimePoint, b: TimePoint) -> Ordering {
        if a.domain == b.domain {
            a.edge.cmp(&b.edge)
        } else {
            self.cmp_cross(a, b)
        }
    }

    #[inline(always)]
    pub fn later_points(&self, a: TimePoint, b: TimePoint) -> TimePoint {
        if self.cmp_points(a, b) == Ordering::Less {
            b
        } else {
            a
        }
    }

    #[inline(always)]
    pub fn align_points(
        &self,
        phase: u64,
        quantum: u64,
        domain: Domain,
        target: TimePoint,
    ) -> TimePoint {
        if target.domain == domain {
            TimePoint {
                domain,
                edge: align_grid(phase, quantum, target.edge),
            }
        } else {
            self.align_cross(phase, quantum, domain, target)
        }
    }

    #[inline(always)]
    pub fn md_tick_floor(&self, t: TimePoint) -> u64 {
        match t.domain {
            Domain::Md => t.edge,
            Domain::Cd => fable_cd_tick(self.cd_phase_ticks(), t.edge),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_is_567_over_44() {
        // 3 * MCLK / 12.5e6 with MCLK = 590_625_000/11.
        let num = 3u128 * 590_625_000;
        let den = 11u128 * 12_500_000;
        assert_eq!(num / gcd(num, den), 567);
        assert_eq!(den / gcd(num, den), 44);
    }

    fn gcd(mut a: u128, mut b: u128) -> u128 {
        while b != 0 {
            let t = a % b;
            a = b;
            b = t;
        }
        a
    }

    #[test]
    fn fable_quantizes_sub_edge_and_astra_does_not() {
        let f = FableClock::new(0);
        let a = AstraClock::new(0);
        let md = TimePoint::md(12);
        let cd = TimePoint::cd(1);
        assert_eq!(f.md_tick_floor(cd), 12);
        assert_eq!(f.cmp(md, cd), Ordering::Equal);
        assert_eq!(a.cmp(md, cd), Ordering::Less, "12 ticks is before 12.886…");
        assert_eq!(a.md_tick_ceil_for_cd(1), 13);
    }

    #[test]
    fn align_md_waiting_on_cd_edge_differs() {
        let target = TimePoint::cd(1);
        let f = FableClock::new(0).align(12, 21, Domain::Md, target);
        let a = AstraClock::new(0).align(12, 21, Domain::Md, target);
        assert_eq!(f, TimePoint::md(12));
        assert_eq!(a, TimePoint::md(33));
    }

    #[test]
    fn cd_waiting_on_md_tick_agrees() {
        // Edge 1 is 12.886 ticks, so tick 13 is not yet reached; edge 2 is.
        let target = TimePoint::md(13);
        let f = FableClock::new(0).align(0, 1, Domain::Cd, target);
        let a = AstraClock::new(0).align(0, 1, Domain::Cd, target);
        assert_eq!(f, a);
        assert_eq!(f, TimePoint::cd(2));
    }

    #[test]
    fn rebase_preserves_cross_order() {
        let mut clock = AstraClock::new(0);
        let samples = [
            TimePoint::md(0),
            TimePoint::md(12),
            TimePoint::md(13),
            TimePoint::md(567),
            TimePoint::cd(0),
            TimePoint::cd(1),
            TimePoint::cd(44),
        ];
        let before: Vec<_> = samples
            .iter()
            .flat_map(|x| samples.iter().map(|y| clock.cmp(*x, *y)))
            .collect();
        // One coincidence period: origins move to (567, 44). Points behind
        // that origin are not comparable; the same absolute offsets, shifted
        // by the period, must keep their order.
        let k = clock.maybe_rebase(567 + 100, Some(44 + 10), 100);
        assert_eq!(k, 1);
        assert_eq!(clock.md_origin, SUB_CYCLE_NUM);
        assert_eq!(clock.cd_origin, SUB_CYCLE_DEN);
        let shift = |t: TimePoint| match t.domain {
            Domain::Md => TimePoint::md(t.edge + SUB_CYCLE_NUM),
            Domain::Cd => TimePoint::cd(t.edge + SUB_CYCLE_DEN),
        };
        let after: Vec<_> = samples
            .iter()
            .flat_map(|x| samples.iter().map(|y| clock.cmp(shift(*x), shift(*y))))
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn align_const_quanta_match_the_general_division() {
        fn general(phase: u64, quantum: u64, target: u64) -> u64 {
            if quantum == 0 || target <= phase {
                return phase.max(target);
            }
            let delta = target - phase;
            let steps = (delta + quantum - 1) / quantum;
            phase + steps * quantum
        }
        for quantum in [0u64, 1, 7, 21, 45, 44] {
            for phase in [0u64, 3, 12, 21] {
                for target in [0u64, 1, 6, 7, 20, 21, 44, 45, 100, 567, 10_260] {
                    assert_eq!(
                        align_grid(phase, quantum, target),
                        general(phase, quantum, target),
                        "q {quantum} phase {phase} target {target}"
                    );
                    match quantum {
                        1 => assert_eq!(
                            align_const::<1>(phase, target),
                            align_grid(phase, 1, target)
                        ),
                        7 => assert_eq!(
                            align_const::<7>(phase, target),
                            align_grid(phase, 7, target)
                        ),
                        21 => assert_eq!(
                            align_const::<21>(phase, target),
                            align_grid(phase, 21, target)
                        ),
                        45 => assert_eq!(
                            align_const::<45>(phase, target),
                            align_grid(phase, 45, target)
                        ),
                        _ => {}
                    }
                }
            }
        }
    }

    #[test]
    fn same_domain_is_integer_order() {
        for kind in [TimebaseKind::Fable, TimebaseKind::Astra] {
            let c = Clock::new(kind, 0);
            assert_eq!(
                c.as_tb().cmp(TimePoint::md(5), TimePoint::md(6)),
                Ordering::Less
            );
            assert_eq!(
                c.as_tb().cmp(TimePoint::cd(3), TimePoint::cd(3)),
                Ordering::Equal
            );
        }
    }
}

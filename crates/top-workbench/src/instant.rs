// SPDX-License-Identifier: MPL-2.0
//! Exact bench instants (ADR-0040 §2.3).

use core::{cmp::Ordering, num::NonZeroU64};

use top_host_api::Ratio;
use top_time::{DomainId, Time};

/// Seconds since bench power-on: `ticks * den / num`, where `num / den` is a
/// tick rate in lowest terms.
///
/// Equality and order are those of the rational value, so instants of seats
/// with different rates compare directly.
#[derive(Clone, Copy, Debug)]
pub struct Instant {
    ticks: u64,
    num: NonZeroU64,
    den: NonZeroU64,
}

impl Instant {
    /// Bench power-on.
    pub const ZERO: Self = Self {
        ticks: 0,
        num: NonZeroU64::MIN,
        den: NonZeroU64::MIN,
    };

    /// The value as `(numerator, denominator)` seconds, for display and
    /// pacing. The pair is not in lowest terms.
    #[must_use]
    pub fn seconds(self) -> (u128, u64) {
        (
            u128::from(self.ticks) * u128::from(self.den.get()),
            self.num.get(),
        )
    }

    /// The count on the grid of the clock that made this instant.
    pub(crate) const fn ticks(self) -> u64 {
        self.ticks
    }

    /// The left side of the comparison `ticks * den * other.num`.
    fn scaled(self, other: Self) -> [u64; 3] {
        let (high, low) = split(u128::from(self.ticks) * u128::from(self.den.get()));
        let scale = u128::from(other.num.get());
        let (carry, limb0) = split(u128::from(low) * scale);
        // (2^64 - 1)^2 + 2^64 - 1 is below 2^128.
        let (limb2, limb1) = split(u128::from(high) * scale + u128::from(carry));
        [limb2, limb1, limb0]
    }
}

impl Ord for Instant {
    fn cmp(&self, other: &Self) -> Ordering {
        self.scaled(*other).cmp(&other.scaled(*self))
    }
}

impl PartialOrd for Instant {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Instant {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Instant {}

/// High and low halves.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the low half is the low 64 bits by definition"
)]
const fn split(value: u128) -> (u64, u64) {
    ((value >> 64) as u64, value as u64)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockError {
    /// A rate of zero ticks per second.
    ZeroRate,
    /// The time lies on another grid than the seat's.
    ForeignDomain,
    /// The time is before the seat's anchor.
    BeforeAnchor,
    /// The edge count plus the phase does not fit in 64 bits.
    Horizon,
}

/// The place of one seat's grid on the bench.
///
/// At its anchor edge the seat stands a whole number of its own ticks after
/// bench power-on. The anchor starts at the seat's first cut, `phase` ticks
/// in, and moves when the seat waited (rule group H) or when its cut jumped.
/// Because the distance is counted on the seat's own grid, waiting never
/// brings in another seat's denominator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SeatClock {
    num: NonZeroU64,
    den: NonZeroU64,
    phase: u64,
    anchor: Time,
    ticks: u64,
}

impl SeatClock {
    /// `cut` is the seat's cut at bench power-on. `phase` counts the seat's
    /// ticks from bench power-on to that edge.
    ///
    /// # Errors
    /// [`ClockError::ZeroRate`] for a rate of zero.
    pub fn new(rate: Ratio, cut: Time, phase: u64) -> Result<Self, ClockError> {
        let num = NonZeroU64::new(rate.numerator).ok_or(ClockError::ZeroRate)?;
        let common = gcd(num, rate.denominator);
        let reduce = |value: NonZeroU64| NonZeroU64::new(value.get() / common.get());
        Ok(Self {
            num: reduce(num).unwrap_or(num),
            den: reduce(rate.denominator).unwrap_or(rate.denominator),
            phase,
            anchor: cut,
            ticks: phase,
        })
    }

    /// Ticks per second in lowest terms.
    #[must_use]
    pub const fn rate(&self) -> Ratio {
        Ratio {
            numerator: self.num.get(),
            denominator: self.den,
        }
    }

    #[must_use]
    pub const fn domain(&self) -> DomainId {
        self.anchor.domain
    }

    #[must_use]
    pub const fn phase(&self) -> u64 {
        self.phase
    }

    /// The anchor edge and its distance from bench power-on in own ticks.
    #[must_use]
    pub const fn anchor(&self) -> (Time, u64) {
        (self.anchor, self.ticks)
    }

    /// Say that the seat stands at `edge`, `ticks` after bench power-on.
    pub(crate) const fn set_anchor(&mut self, edge: u64, ticks: u64) {
        self.anchor.edge = edge;
        self.ticks = ticks;
    }

    /// The bench instant of one of the seat's edges.
    ///
    /// # Errors
    /// Refuses a foreign grid, an edge before the anchor and an edge whose
    /// distance from bench power-on does not fit in 64 bits.
    pub fn instant(&self, at: Time) -> Result<Instant, ClockError> {
        let edge = at
            .edge_on(self.anchor.domain)
            .map_err(|_| ClockError::ForeignDomain)?;
        let ticks = edge
            .checked_sub(self.anchor.edge)
            .ok_or(ClockError::BeforeAnchor)?
            .checked_add(self.ticks)
            .ok_or(ClockError::Horizon)?;
        Ok(self.at_ticks(ticks))
    }

    /// The first edge of this seat at or after `instant`, never before the
    /// anchor. `None` when that edge is beyond the 64-bit horizon.
    #[must_use]
    pub fn first_edge_at_or_after(&self, instant: Instant) -> Option<Time> {
        let ahead = self.first_tick(instant)?.saturating_sub(self.ticks);
        Some(Time {
            domain: self.anchor.domain,
            edge: self.anchor.edge.checked_add(ahead)?,
        })
    }

    pub(crate) const fn at_ticks(&self, ticks: u64) -> Instant {
        Instant {
            ticks,
            num: self.num,
            den: self.den,
        }
    }

    /// The first tick of this grid at or after `instant`, counted from bench
    /// power-on.
    ///
    /// Bisection over the exact comparison. It needs no 192-bit division.
    pub(crate) fn first_tick(&self, instant: Instant) -> Option<u64> {
        if (instant.num, instant.den) == (self.num, self.den) {
            return Some(instant.ticks);
        }
        if self.at_ticks(u64::MAX) < instant {
            return None;
        }
        let (mut low, mut high) = (0, u64::MAX);
        while low < high {
            let middle = low + (high - low) / 2;
            if self.at_ticks(middle) < instant {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Some(low)
    }
}

const fn gcd(a: NonZeroU64, b: NonZeroU64) -> NonZeroU64 {
    let (mut a, mut b) = (a, b.get());
    while let Some(divisor) = NonZeroU64::new(b) {
        b = a.get() % b;
        a = divisor;
    }
    a
}

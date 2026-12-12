// SPDX-License-Identifier: MPL-2.0
use core::cmp::Ordering;
use top_state::pod_struct;
use top_time::{ClockDef, Time, Timebase};

/// When the received level follows the source (ADR-0002 §6). A board-table
/// entry per (line, receiver), so machine identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// The received level is the source level.
    Direct,
    /// `d` flip-flops on the receiver's clock, `d >= 1`.
    Stages(u8),
    /// A level passes once two consecutive receiver edges sample it: the
    /// `/IPL` pins of a 68000.
    EqualSamples,
}

impl Filter {
    /// Taps a receiving record needs for this filter. `None` for
    /// `Stages(0)`, which is not a filter: no delay is `Direct`.
    #[must_use]
    pub const fn taps(self) -> Option<usize> {
        match self {
            Self::Direct => Some(0),
            Self::Stages(0) => None,
            Self::Stages(depth) => Some(depth as usize),
            Self::EqualSamples => Some(1),
        }
    }
}

/// Which changes of the received level count as edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeRule {
    None,
    /// A change of the received level to this value counts.
    Into(u8),
}

impl EdgeRule {
    fn counts(self, before: u8, after: u8) -> u64 {
        u64::from(before != after && self == Self::Into(after))
    }
}

/// What one sample reads from one receiving record: the level, the
/// receiver edge since which a clocked filter has shown it (zero under
/// `Direct`), and the count of qualifying edges so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Received {
    pub level: u8,
    pub since: u64,
    pub edge_id: u64,
}

pod_struct!(Received { 1 => level: u8, 2 => since: u64, 3 => edge_id: u64 });

/// The receiving record of one (line, receiver) pair, with `N` filter taps
/// (ADR-0002 §6). It is machine state. Only the source side and the
/// receiver's clock change it: a receiver accepts an edge by remembering
/// the `edge_id` it read, never by writing here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receiving<const N: usize> {
    pub level: u8,
    pub prev: u8,
    pub changed_at: Time,
    pub taps: [u8; N],
    pub tap_edge: u64,
    pub seen: u8,
    pub seen_at: u64,
    pub was: u8,
    pub was_at: u64,
    pub edge_id: u64,
    asserted_at: u64,
    released_at: Option<u64>,
}

impl<const N: usize> Default for Receiving<N> {
    fn default() -> Self {
        Self::new(0, Time::md(0), Filter::Direct)
    }
}

pod_struct!([const N: usize] Receiving<N> {
    1 => level: u8, 2 => prev: u8, 3 => changed_at: Time, 4 => taps: [u8; N],
    5 => tap_edge: u64, 6 => seen: u8, 7 => seen_at: u64, 8 => was: u8,
    9 => was_at: u64, 10 => edge_id: u64,
    11 => asserted_at: u64, 12 => released_at: Option<u64>,
});

/// Immutable receiver configuration. The source side and the scheduler use
/// it to advance a record. The core sees only a `Received` copy.
#[derive(Clone, Copy, Debug)]
pub struct Receiver {
    pub clock: ClockDef,
    pub filter: Filter,
    pub edge_rule: EdgeRule,
}

impl<const N: usize> Receiving<N> {
    /// Whether a record with `N` taps can run this filter. A composition
    /// checks every line of its table with this when it is built; a record
    /// driven with a filter it cannot run never changes its received level.
    #[must_use]
    pub const fn supports(filter: Filter) -> bool {
        match filter.taps() {
            Some(taps) => taps <= N,
            None => false,
        }
    }

    /// The power-on record: every stage holds the line's inactive level.
    #[must_use]
    pub const fn new(inactive: u8, at: Time, filter: Filter) -> Self {
        let stage_initial = match filter {
            Filter::Direct => 0,
            _ => inactive,
        };
        Self {
            level: inactive,
            prev: inactive,
            changed_at: at,
            taps: [stage_initial; N],
            tap_edge: 0,
            seen: stage_initial,
            seen_at: 0,
            was: stage_initial,
            was_at: 0,
            edge_id: 0,
            asserted_at: 0,
            released_at: None,
        }
    }

    /// Source-side change. Repeated writes at the same instant coalesce.
    pub fn drive(&mut self, timebase: &impl Timebase, receiver: &Receiver, level: u8, at: Time) {
        self.advance(timebase, receiver, at);
        let same = timebase.cmp(at, self.changed_at) == Ordering::Equal;
        if same && receiver.filter == Filter::Direct {
            self.edge_id = self
                .edge_id
                .saturating_sub(receiver.edge_rule.counts(self.prev, self.level));
        }
        if !same {
            self.prev = self.level;
        }
        self.level = level;
        self.changed_at = at;
        if receiver.filter == Filter::Direct {
            self.edge_id = self
                .edge_id
                .saturating_add(receiver.edge_rule.counts(self.prev, self.level));
        }
    }

    /// Advances the clocked filter through the given instant. After its
    /// taps settle, remaining identical samples can be skipped.
    pub fn advance(&mut self, timebase: &impl Timebase, receiver: &Receiver, through: Time) {
        let (depth, equal) = match receiver.filter {
            Filter::Direct => return,
            Filter::Stages(d) => (usize::from(d), false),
            Filter::EqualSamples => (1, true),
        };
        debug_assert!(Self::supports(receiver.filter), "unvalidated line table");
        let Some(taps) = self.taps.get_mut(..depth).filter(|taps| !taps.is_empty()) else {
            return;
        };
        let clock = &receiver.clock;
        let period = u64::from(clock.period.get());
        let mut edge = timebase.align_after(
            clock,
            Time {
                domain: clock.domain,
                edge: self.tap_edge,
            },
        );
        // At most depth + one samples are needed, including a sample of the
        // previous level coincident with the last source change.
        for _ in 0..=depth {
            let at = Time {
                domain: clock.domain,
                edge,
            };
            if timebase.cmp(at, through) == Ordering::Greater {
                return;
            }
            let source = if timebase.cmp(at, self.changed_at) == Ordering::Greater {
                self.level
            } else {
                self.prev
            };
            let sampled = if equal {
                (taps[0] == source).then_some(source)
            } else {
                taps.rotate_right(1);
                Some(if depth == 1 { source } else { taps[depth - 1] })
            };
            taps[0] = source;
            self.tap_edge = edge;
            if let Some(level) = sampled.filter(|&level| level != self.seen) {
                self.was = self.seen;
                self.was_at = self.seen_at;
                self.seen = level;
                self.seen_at = edge;
                let count = receiver.edge_rule.counts(self.was, self.seen);
                self.edge_id = self.edge_id.saturating_add(count);
                if let (Filter::Stages(1), EdgeRule::Into(asserted)) =
                    (receiver.filter, receiver.edge_rule)
                {
                    if count != 0 {
                        self.asserted_at = edge;
                        self.released_at = None;
                    } else if self.was == asserted && self.edge_id != 0 {
                        self.released_at = Some(edge);
                    }
                }
            }
            let Some(next) = edge.checked_add(period) else {
                return;
            };
            edge = next;
        }
        let after = timebase.align_after(clock, through);
        if let Some(last) = after.checked_sub(period) {
            self.tap_edge = self.tap_edge.max(last);
        }
    }

    /// Whether the capture latches are ones `advance` leaves behind in a
    /// one-stage record whose rule counts changes into `asserted`. The
    /// stage holds the received level. Before the first counted edge there
    /// is no capture and no release. After it, a level still asserted was
    /// captured when it was first seen, and a released one was captured
    /// when the previous level was first seen and released when this one
    /// was.
    #[must_use]
    pub fn captures_valid(&self, asserted: u8) -> bool {
        let latches = if self.edge_id == 0 {
            self.asserted_at == 0 && self.released_at.is_none()
        } else if self.seen == asserted {
            self.asserted_at == self.seen_at && self.released_at.is_none()
        } else {
            self.asserted_at == self.was_at && self.released_at == Some(self.seen_at)
        };
        // The level before the one seen is a different level, unless no
        // change has been seen since power-on.
        let history = if self.seen_at == 0 {
            self.was == self.seen && self.was_at == 0
        } else {
            self.was != self.seen
        };
        latches
            && history
            && self.was_at <= self.seen_at
            && self.taps.first().is_none_or(|tap| *tap == self.seen)
    }

    /// Whether a record driven through `Filter::Direct` is one `drive` can
    /// leave behind. Only the levels, the change time and the edge count
    /// move; every stage latch keeps its power-on value, and a rule that
    /// counts nothing counts no edge. Levels are at most `max`.
    #[must_use]
    pub fn direct_valid(&self, receiver: &Receiver, max: u8) -> bool {
        self.level <= max
            && self.prev <= max
            && self.taps.iter().all(|tap| *tap == 0)
            && (self.tap_edge, self.seen_at, self.was_at, self.asserted_at) == (0, 0, 0, 0)
            && (self.seen, self.was, self.released_at) == (0, 0, None)
            && (self.edge_id == 0 || !matches!(receiver.edge_rule, EdgeRule::None))
    }

    /// Reads a one-stage, Into-filtered record after it has advanced
    /// through the start edge, including any capture on that edge.
    #[must_use]
    pub fn async_input(&self, receiver: &Receiver) -> crate::AsyncIn {
        debug_assert!(Self::supports(receiver.filter));
        debug_assert_eq!(receiver.filter, Filter::Stages(1));
        debug_assert!(matches!(receiver.edge_rule, EdgeRule::Into(_)));
        crate::AsyncIn {
            level: self.seen,
            edge_id: self.edge_id,
            since: self.asserted_at,
            released: self.released_at,
        }
    }

    /// The receiver edge at which the received level next changes if the
    /// source stays as it is: a stage transition, which is a change bound
    /// for the receiver and a source in the scheduler's loop (ADR-0002
    /// §6). `None` under `Direct`, and once the filter has settled.
    #[must_use]
    pub fn next_transition(&self, timebase: &impl Timebase, receiver: &Receiver) -> Option<u64> {
        let depth = receiver.filter.taps().filter(|&taps| taps != 0)?;
        let clock = &receiver.clock;
        let mut edge = timebase.align_after(
            clock,
            Time {
                domain: clock.domain,
                edge: self.tap_edge,
            },
        );
        let mut ahead = *self;
        for _ in 0..=depth {
            ahead.advance(
                timebase,
                receiver,
                Time {
                    domain: clock.domain,
                    edge,
                },
            );
            if ahead.seen_at == edge && ahead.seen != self.seen {
                return Some(edge);
            }
            edge = edge.checked_add(u64::from(clock.period.get()))?;
        }
        None
    }

    /// What a sample at `edge` of the receiver's clock reads. The record
    /// must have been advanced through that edge. The sample sees the
    /// value before any change made on its own edge (the instant law).
    #[inline]
    #[must_use]
    pub fn sample(&self, timebase: &impl Timebase, receiver: &Receiver, edge: u64) -> Received {
        let at = Time {
            domain: receiver.clock.domain,
            edge,
        };
        let (before, prior, current, prior_at, current_at) = match receiver.filter {
            Filter::Direct => (
                timebase.cmp(at, self.changed_at) != Ordering::Greater,
                self.prev,
                self.level,
                0,
                0,
            ),
            _ => (
                edge <= self.seen_at,
                self.was,
                self.seen,
                self.was_at,
                self.seen_at,
            ),
        };
        if before {
            Received {
                level: prior,
                since: prior_at,
                edge_id: self
                    .edge_id
                    .saturating_sub(receiver.edge_rule.counts(prior, current)),
            }
        } else {
            Received {
                level: current,
                since: current_at,
                edge_id: self.edge_id,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::NonZeroU32;
    use top_time::{DomainId, DomainTimebase, Epoch, Ratio};

    const TIME: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);

    fn clocked(period: u32, filter: Filter, edge_rule: EdgeRule) -> Receiver {
        Receiver {
            clock: ClockDef {
                domain: DomainId::Md,
                period: NonZeroU32::new(period).unwrap(),
                phase: 0,
                cost: Ratio::IDENTITY,
            },
            filter,
            edge_rule,
        }
    }

    fn receiver(filter: Filter) -> Receiver {
        clocked(4, filter, EdgeRule::Into(1))
    }

    fn read<const N: usize>(line: &mut Receiving<N>, recv: &Receiver, edge: u64) -> Received {
        line.advance(&TIME, recv, Time::md(edge));
        line.sample(&TIME, recv, edge)
    }

    #[test]
    fn capture_latches_follow_the_received_level() {
        let recv = clocked(4, Filter::Stages(1), EdgeRule::Into(1));
        // Asserted from power-on, as a held reset is: no edge is counted.
        let mut line = Receiving::<1>::new(1, Time::md(0), Filter::Stages(1));
        assert!(line.captures_valid(1));
        let mut reached = [line; 3];
        for (slot, (level, at)) in reached.iter_mut().zip([(0, 5), (1, 21), (0, 30)]) {
            line.drive(&TIME, &recv, level, Time::md(at));
            assert!(line.captures_valid(1));
            line.advance(&TIME, &recv, Time::md(at + 7));
            assert!(line.captures_valid(1));
            *slot = line;
        }
        let [never, held, released] = reached;
        assert_eq!((never.edge_id, held.edge_id, released.edge_id), (0, 1, 1));
        assert_eq!(
            (held.seen, held.asserted_at, held.released_at),
            (1, 24, None)
        );
        assert_eq!((released.asserted_at, released.released_at), (24, Some(32)));
        // Each latch moved alone leaves a record no advance produces.
        for valid in reached {
            for field in 0..7 {
                let mut forged = valid;
                match field {
                    0 => forged.edge_id = u64::from(forged.edge_id == 0),
                    1 => forged.asserted_at += 4,
                    2 => forged.released_at = Some(forged.released_at.map_or(4, |at| at + 4)),
                    3 => forged.seen ^= 1,
                    4 => forged.taps[0] ^= 1,
                    5 => forged.was_at = forged.seen_at + 4,
                    // A change is seen only to a different level.
                    _ => forged.was = forged.seen,
                }
                assert!(!forged.captures_valid(1), "{field} of {valid:?}");
            }
        }
        // With no change seen since power-on, the level before is the same.
        let power_on = Receiving::<1>::new(1, Time::md(0), Filter::Stages(1));
        let mut forged = power_on;
        forged.was ^= 1;
        assert!(!forged.captures_valid(1));
    }

    #[test]
    fn a_direct_record_moves_only_its_levels_change_time_and_edge_count() {
        let none = clocked(4, Filter::Direct, EdgeRule::None);
        let into = receiver(Filter::Direct);
        let mut quiet = Receiving::<0>::default();
        let mut counted = Receiving::<0>::default();
        for (level, at) in [(1, 5), (0, 9), (1, 30)] {
            quiet.drive(&TIME, &none, level, Time::md(at));
            counted.drive(&TIME, &into, level, Time::md(at));
            assert!(quiet.direct_valid(&none, 1));
            assert!(counted.direct_valid(&into, 1));
        }
        assert_eq!((quiet.edge_id, counted.edge_id), (0, 2));
        // A rule that counts nothing counts no edge.
        assert!(!counted.direct_valid(&none, 1));
        let mut stages = Receiving::<1>::default();
        stages.drive(&TIME, &into, 1, Time::md(5));
        assert!(stages.direct_valid(&into, 1));
        for field in 0..9 {
            let mut forged = stages;
            match field {
                0 => forged.level = 2,
                1 => forged.prev = 2,
                2 => forged.taps[0] = 1,
                3 => forged.tap_edge = 4,
                4 => forged.seen_at = 4,
                5 => forged.was_at = 4,
                6 => forged.asserted_at = 4,
                7 => forged.seen = 1,
                _ => forged.released_at = Some(4),
            }
            assert!(!forged.direct_valid(&into, 1), "{field}");
        }
        let mut was = stages;
        was.was = 1;
        assert!(!was.direct_valid(&into, 1));
    }

    #[test]
    fn async_input_reads_captures_on_the_receiver_clock() {
        use crate::AsyncIn;

        // Active-low reset, one stage on a 4-tick clock (ADR-0007 §5).
        let recv = clocked(4, Filter::Stages(1), EdgeRule::Into(0));
        let mut line = Receiving::<2>::new(1, Time::md(0), Filter::Stages(1));
        let read = |line: &mut Receiving<2>, through: u64| {
            line.advance(&TIME, &recv, Time::md(through));
            line.async_input(&recv)
        };
        let idle = AsyncIn {
            level: 1,
            edge_id: 0,
            since: 0,
            released: None,
        };

        // Captured at the first clock edge strictly after the change.
        line.drive(&TIME, &recv, 0, Time::md(5));
        assert_eq!(read(&mut line, 7), idle);
        let asserted = AsyncIn {
            level: 0,
            edge_id: 1,
            since: 8,
            released: None,
        };
        assert_eq!(read(&mut line, 8), asserted);

        line.drive(&TIME, &recv, 1, Time::md(13));
        assert_eq!(read(&mut line, 15), asserted);
        let released = AsyncIn {
            level: 1,
            released: Some(16),
            ..asserted
        };
        assert_eq!(read(&mut line, 16), released);

        // A pulse wholly between two edges is never captured.
        line.drive(&TIME, &recv, 0, Time::md(17));
        line.drive(&TIME, &recv, 1, Time::md(18));
        assert_eq!(read(&mut line, 20), released);

        // A change on an edge reads as the level before it there.
        line.drive(&TIME, &recv, 0, Time::md(24));
        assert_eq!(read(&mut line, 24), released);
        assert_eq!(
            read(&mut line, 28),
            AsyncIn {
                level: 0,
                edge_id: 2,
                since: 28,
                released: None,
            }
        );
    }

    #[test]
    fn direct_coalesces_changes_and_reads_the_prior_edge_count() {
        let recv = receiver(Filter::Direct);
        let mut line = Receiving::<2>::default();
        line.drive(&TIME, &recv, 1, Time::md(4));
        line.drive(&TIME, &recv, 0, Time::md(4));
        assert_eq!(line.edge_id, 0);

        line.drive(&TIME, &recv, 1, Time::md(6));
        line.drive(&TIME, &recv, 0, Time::md(7));
        line.drive(&TIME, &recv, 1, Time::md(8));
        assert_eq!(
            line.sample(&TIME, &recv, 8),
            Received {
                level: 0,
                since: 0,
                edge_id: 1
            }
        );
        assert_eq!(
            line.sample(&TIME, &recv, 9),
            Received {
                level: 1,
                since: 0,
                edge_id: 2
            }
        );
        assert_eq!(line.next_transition(&TIME, &recv), None);
    }

    /// ADR-0002 §6, failing scenario (c): a second edge on the instant of
    /// the accepting sample is neither seen early nor lost.
    #[test]
    fn an_edge_on_the_accepting_sample_is_kept_for_the_next_one() {
        let recv = receiver(Filter::Direct);
        let mut nmi = Receiving::<0>::default();
        nmi.drive(&TIME, &recv, 1, Time::md(4));
        nmi.drive(&TIME, &recv, 0, Time::md(6));
        nmi.drive(&TIME, &recv, 1, Time::md(8));
        let accepted = nmi.sample(&TIME, &recv, 8).edge_id;
        assert_eq!(accepted, 1);
        assert_eq!(nmi.sample(&TIME, &recv, 12).edge_id, 2);
        // Either tie order of two changes at one instant counts the same.
        let mut tied = Receiving::<0>::default();
        tied.drive(&TIME, &recv, 1, Time::md(4));
        tied.drive(&TIME, &recv, 0, Time::md(8));
        tied.drive(&TIME, &recv, 1, Time::md(8));
        assert_eq!(tied.sample(&TIME, &recv, 9).edge_id, 1);
    }

    #[test]
    fn stage_and_equal_sample_transitions_are_invisible_on_their_edge() {
        for filter in [Filter::Stages(2), Filter::EqualSamples] {
            let recv = receiver(filter);
            let mut line = Receiving::<2>::new(0, Time::md(0), filter);
            assert_eq!(line.next_transition(&TIME, &recv), None);
            line.drive(&TIME, &recv, 1, Time::md(4));
            assert_eq!(line.next_transition(&TIME, &recv), Some(12));
            line.advance(&TIME, &recv, Time::md(12));
            assert_eq!(line.sample(&TIME, &recv, 12), Received::default());
            assert_eq!(
                line.sample(&TIME, &recv, 13),
                Received {
                    level: 1,
                    since: 12,
                    edge_id: 1
                }
            );
            assert_eq!(line.next_transition(&TIME, &recv), None);
        }
    }

    #[test]
    fn equal_sample_filter_rejects_one_sample_pulse() {
        let recv = receiver(Filter::EqualSamples);
        let mut line = Receiving::<1>::new(0, Time::md(0), recv.filter);
        line.drive(&TIME, &recv, 1, Time::md(6));
        line.drive(&TIME, &recv, 0, Time::md(9));
        assert_eq!(line.next_transition(&TIME, &recv), None);
        line.advance(&TIME, &recv, Time::md(1_000));
        assert_eq!(line.sample(&TIME, &recv, 1_000), Received::default());
    }

    /// ADR-0002 §6, failing scenario (d): a 68000 with clock edges at 0,
    /// 21, 42, 63 and 84 whose `/IPL` code is 6 from 30 to 50.
    #[test]
    fn ipl_code_present_for_one_clock_reaches_only_a_stage_chain() {
        let pulse = |filter| {
            let recv = clocked(21, filter, EdgeRule::Into(7));
            let mut ipl = Receiving::<2>::new(0, Time::md(0), filter);
            ipl.drive(&TIME, &recv, 6, Time::md(30));
            ipl.drive(&TIME, &recv, 0, Time::md(50));
            (recv, ipl)
        };

        // `Direct` shows the 6 to a sample at 42.
        let (recv, mut ipl) = pulse(Filter::Direct);
        assert_eq!(read(&mut ipl, &recv, 42).level, 6);
        // A chain of two only moves it: 6 from 63 to 84, read by a sample at 84.
        let (recv, mut ipl) = pulse(Filter::Stages(2));
        assert_eq!(ipl.next_transition(&TIME, &recv), Some(63));
        assert_eq!(read(&mut ipl, &recv, 63).level, 0);
        assert_eq!(read(&mut ipl, &recv, 84).level, 6);
        assert_eq!(ipl.next_transition(&TIME, &recv), None);
        assert_eq!(read(&mut ipl, &recv, 105).level, 0);
        let (recv, mut ipl) = pulse(Filter::EqualSamples);
        for edge in [42, 63, 84, 105, 126] {
            assert_eq!(read(&mut ipl, &recv, edge), Received::default());
        }

        // A 6 that stands is received at 63, the second edge that samples it.
        let recv = clocked(21, Filter::EqualSamples, EdgeRule::Into(7));
        let mut ipl = Receiving::<1>::new(0, Time::md(0), recv.filter);
        ipl.drive(&TIME, &recv, 6, Time::md(30));
        assert_eq!(ipl.next_transition(&TIME, &recv), Some(63));
        assert_eq!(read(&mut ipl, &recv, 63).level, 0);
        assert_eq!(
            read(&mut ipl, &recv, 64),
            Received {
                level: 6,
                since: 63,
                edge_id: 0
            }
        );
        // The rule counts rising edges into 7 only, as the core sees them.
        ipl.drive(&TIME, &recv, 7, Time::md(70));
        assert_eq!(ipl.next_transition(&TIME, &recv), Some(105));
        assert_eq!(read(&mut ipl, &recv, 105).edge_id, 0);
        assert_eq!(
            read(&mut ipl, &recv, 126),
            Received {
                level: 7,
                since: 105,
                edge_id: 1
            }
        );
    }

    /// A lazy record equals one stepped on every receiver edge, and
    /// `next_transition` names each change of the received level.
    #[test]
    fn lazy_advance_equals_stepping_every_edge() {
        let changes = [(5, 1), (9, 0), (10, 1), (31, 0), (33, 1), (34, 0), (60, 1)];
        for filter in [Filter::Stages(1), Filter::Stages(3), Filter::EqualSamples] {
            let recv = receiver(filter);
            let mut lazy = Receiving::<3>::new(0, Time::md(0), filter);
            let mut stepped = lazy;
            let mut pending = changes.iter().peekable();
            for edge in 1..100 {
                let predicted = stepped.next_transition(&TIME, &recv);
                stepped.advance(&TIME, &recv, Time::md(edge));
                assert_eq!(
                    predicted == Some(edge),
                    stepped.seen_at == edge,
                    "{filter:?} at {edge}"
                );
                if let Some(&&(at, level)) = pending.peek() {
                    if at == edge {
                        lazy.drive(&TIME, &recv, level, Time::md(at));
                        stepped.drive(&TIME, &recv, level, Time::md(at));
                        pending.next();
                    }
                }
                if edge % 7 == 0 {
                    lazy.advance(&TIME, &recv, Time::md(edge));
                    assert_eq!(lazy, stepped, "{filter:?} at {edge}");
                }
            }
            assert_ne!(stepped.edge_id, 0, "{filter:?}");
        }
    }

    #[test]
    fn a_record_supports_only_filters_that_fit_its_taps() {
        assert!(Receiving::<0>::supports(Filter::Direct));
        assert!(!Receiving::<0>::supports(Filter::EqualSamples));
        assert!(Receiving::<1>::supports(Filter::EqualSamples));
        assert!(Receiving::<2>::supports(Filter::Stages(2)));
        assert!(!Receiving::<2>::supports(Filter::Stages(3)));
        assert!(!Receiving::<8>::supports(Filter::Stages(0)));
    }
}

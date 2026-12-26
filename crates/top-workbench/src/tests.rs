// SPDX-License-Identifier: MPL-2.0
//! Synthetic seats of unequal rates.

use alloc::{format, string::ToString, vec, vec::Vec};
use core::num::NonZeroU64;

use top_host_api::{
    AudioSink, Effect, EffectSink, EventError, HostEvent, HostEventKind, PcmBatch, Ratio,
    ResetKind, StateError, StopReason, VideoOut,
};
use top_time::Time;

use crate::*;

mod cable;
mod early;
mod file;
mod hold;
mod movie;
mod rewind;
mod roll;

const A: SeatIndex = SeatIndex(0);
const B: SeatIndex = SeatIndex(1);

/// `SplitMix64`: a fixed sequence per seed.
struct Sequence(u64);

impl Sequence {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

const fn mix(mut value: u64) -> u64 {
    value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ value >> 31
}

/// A machine whose state is a running digest of its fields and inputs.
struct Pulse {
    rate: Ratio,
    cut: Time,
    field: u64,
    field_end: u64,
    state: u64,
    pads: [u16; 2],
    /// Pause once, this many edges into the current field.
    pause: Option<u64>,
    fail_at: Option<u64>,
    stuck: bool,
    refuse: Option<EventError>,
    /// Refuse to encode.
    mute: bool,
    /// Refuse this many images.
    reject: u8,
    /// Run a begun turn at once, as a seat on its own thread would have by
    /// the time the bench asks for it. Otherwise it runs when asked.
    eager: bool,
    /// The outcome of a turn that ran when it began.
    ran: Option<TurnOutcome>,
    /// Turns that began early.
    begun: u32,
}

impl Pulse {
    fn new(numerator: u64, denominator: u64, field: u64) -> Self {
        Self {
            rate: ratio(numerator, denominator),
            cut: Time::md(1_000),
            field,
            field_end: 1_000 + field,
            state: numerator,
            pads: [0; 2],
            pause: None,
            fail_at: None,
            stuck: false,
            refuse: None,
            mute: false,
            reject: 0,
            eager: false,
            ran: None,
            begun: 0,
        }
    }

    /// One field, or less if the machine pauses.
    fn run(&mut self) -> TurnOutcome {
        if self.stuck {
            return TurnOutcome::Reached;
        }
        if let Some(edges) = self.pause.take() {
            self.cut.edge = self.field_end - self.field + edges;
            return TurnOutcome::Stopped(StopReason {
                cut: self.cut,
                stops: Vec::new(),
                device_errors: Vec::new(),
                step_pending: false,
                field_target: Time::md(self.field_end),
                field_finalized: false,
            });
        }
        self.cut.edge = self.field_end;
        self.field_end += self.field;
        let pads = u64::from(self.pads[0]) << 16 | u64::from(self.pads[1]);
        self.state = mix(self.state ^ self.cut.edge ^ pads << 32);
        if self.fail_at.is_some_and(|edge| self.cut.edge >= edge) {
            return TurnOutcome::Failed(SeatFault::Reported("halt".to_string()));
        }
        TurnOutcome::Reached
    }
}

impl Seat for Pulse {
    fn rate(&self) -> Ratio {
        self.rate
    }

    fn cut(&self) -> Time {
        self.cut
    }

    fn identity(&self) -> SeatIdentity {
        SeatIdentity {
            system: "pulse".to_string(),
            media: [0; 32],
            options: [0; 32],
            law: [0; 16],
        }
    }

    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        if let Some(error) = self.refuse {
            return Err(error);
        }
        for event in events {
            match event.kind {
                HostEventKind::Pad { port, buttons } => self.pads[port as usize] = buttons,
                HostEventKind::Mouse { dx, .. } => {
                    self.state = mix(self.state ^ u64::from(dx.unsigned_abs()));
                }
                HostEventKind::Reset(_) => {
                    self.state = 0;
                    self.fail_at = None;
                }
                _ => return Err(EventError::Unsupported),
            }
        }
        Ok(())
    }

    fn turn(&mut self, bound: TurnBound, _: &mut dyn SeatSink) -> TurnOutcome {
        assert_eq!(bound, TurnBound::Field);
        self.ran.take().unwrap_or_else(|| self.run())
    }

    fn begin(&mut self) {
        assert!(
            self.ran.is_none(),
            "a turn began before the last one was taken"
        );
        self.begun += 1;
        if self.eager {
            self.ran = Some(self.run());
        }
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        if self.mute || self.cut.edge + self.field != self.field_end {
            return Err(StateError::Unsupported);
        }
        let mut bytes = self.cut.edge.to_be_bytes().to_vec();
        bytes.extend(self.state.to_be_bytes());
        bytes.extend(self.pads.iter().flat_map(|pad| pad.to_be_bytes()));
        Ok(SeatImage(bytes))
    }

    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        let word = |at: usize| u64::from_be_bytes(image.0[at..at + 8].try_into().unwrap());
        let pad = |at: usize| u16::from_be_bytes([image.0[at], image.0[at + 1]]);
        self.cut.edge = word(0);
        self.field_end = self.cut.edge + self.field;
        if self.reject > 0 {
            // Fail halfway.
            self.reject -= 1;
            return Err(StateError::Invalid);
        }
        self.state = word(8);
        self.pads = [pad(16), pad(18)];
        Ok(())
    }
}

/// Produces controls from a script seeded by the sample count, and records
/// when it was asked.
#[derive(Default)]
struct Host {
    asked: Vec<(Instant, Vec<SeatIndex>)>,
    motion: bool,
    stray: Option<SeatIndex>,
    sink: Silence,
}

#[derive(Default)]
struct Silence(Mute, Mute);

#[derive(Default)]
struct Mute;

impl AudioSink for Mute {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Mute {
    fn stage(&mut self, _: Effect) {}
}

impl SeatSink for Silence {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        SeatOutputs {
            audio: &mut self.0,
            effects: &mut self.1,
        }
    }

    fn video(&mut self, _: VideoOut<'_>) {}

    fn mark(&mut self) {}

    fn take_back(&mut self) {}
}

impl BenchHost for Host {
    fn sample(&mut self, at: Instant, due: &[SeatIndex]) -> HostSample {
        self.asked.push((at, due.to_vec()));
        let word = mix(self.asked.len() as u64).to_be_bytes();
        let pad = |high: usize| u16::from_be_bytes([word[high], word[high + 1]]);
        let mut direct = Vec::new();
        if self.motion {
            direct.extend(due.iter().map(|&seat| (seat, motion(i32::from(word[4])))));
        }
        direct.extend(self.stray.map(|seat| (seat, motion(1))));
        HostSample {
            pads: vec![pad(0), pad(2)],
            direct,
        }
    }

    fn sink(&mut self, _: SeatIndex) -> &mut dyn SeatSink {
        &mut self.sink
    }
}

fn motion(dx: i32) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Mouse {
            port: 0,
            dx,
            dy: 0,
            buttons: 0,
        },
    }
}

fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

fn clock(numerator: u64, denominator: u64) -> SeatClock {
    SeatClock::new(ratio(numerator, denominator), Time::md(0), 0).unwrap()
}

fn instant(ticks: u64, numerator: u64, denominator: u64) -> Instant {
    clock(numerator, denominator)
        .instant(Time::md(ticks))
        .unwrap()
}

fn straight() -> InputRouter {
    InputRouter::new(vec![
        Route::Seat { seat: A, port: 0 },
        Route::Seat { seat: B, port: 0 },
    ])
}

fn bench(seats: Vec<Pulse>, router: InputRouter) -> Bench<Pulse> {
    Bench::power_on(seats.into_iter().map(|seat| (seat, 0)).collect(), router).unwrap()
}

fn states(bench: &Bench<Pulse>) -> Vec<(u64, u64)> {
    bench
        .seats()
        .map(|(_, seat)| (seat.cut.edge, seat.state))
        .collect()
}

fn order(bench: &mut Bench<Pulse>, turns: usize) -> Vec<u8> {
    let mut host = Host::default();
    (0..turns)
        .map(|_| bench.step(&mut host).unwrap().seat.0)
        .collect()
}

#[test]
fn instants_compare_exactly_at_the_64_bit_extremes() {
    const M: u64 = u64::MAX;
    // M^2 / (M - 1) = M + 1 + 1 / (M - 1) and
    // M (M - 1) / (M - 2) = M + 1 + 2 / (M - 2).
    let less = instant(M, M - 1, M);
    let more = instant(M, M - 2, M - 1);
    assert!(less < more);
    assert!(more > less);
    assert_ne!(less, more);
    assert_eq!(less, less);

    assert!(instant(M - 1, 1, M) < instant(M, 1, M));
    assert!(instant(M, M, 1) < instant(M, M - 1, 1));
    assert_eq!(instant(M, M, 1), instant(1, 1, 1));
    // The same product with its factors exchanged.
    assert_eq!(instant(M, 1, M - 1), instant(M - 1, 1, M));
    assert_eq!(instant(0, M, 1), Instant::ZERO);
}

#[test]
fn instants_agree_with_128_bit_arithmetic_on_small_values() {
    let mut random = Sequence(1);
    for _ in 0..20_000 {
        let mut pick = || {
            (
                random.below(1 << 20),
                1 + random.below(1 << 12),
                1 + random.below(1 << 8),
            )
        };
        let ((ta, na, da), (tb, nb, db)) = (pick(), pick());
        let left = u128::from(ta * da) * u128::from(nb);
        let right = u128::from(tb * db) * u128::from(na);
        assert_eq!(
            instant(ta, na, da).cmp(&instant(tb, nb, db)),
            left.cmp(&right),
            "{ta}*{da}/{na} against {tb}*{db}/{nb}"
        );
    }
}

#[test]
fn a_clock_reduces_its_rate_and_refuses_edges_it_cannot_place() {
    assert_eq!(clock(120, 4).rate(), ratio(30, 1));
    assert_eq!(
        SeatClock::new(ratio(0, 1), Time::md(0), 0),
        Err(ClockError::ZeroRate)
    );
    let late = SeatClock::new(ratio(10, 1), Time::md(100), 5).unwrap();
    assert_eq!(late.instant(Time::md(105)), Ok(instant(1, 1, 1)));
    assert_eq!(late.instant(Time::md(99)), Err(ClockError::BeforeAnchor));
    assert_eq!(late.instant(Time::gb(105)), Err(ClockError::ForeignDomain));
    let far = SeatClock::new(ratio(10, 1), Time::md(0), 1).unwrap();
    assert_eq!(far.instant(Time::md(u64::MAX)), Err(ClockError::Horizon));
}

#[test]
fn a_foreign_instant_reaches_the_first_edge_at_or_after_it() {
    let seat = SeatClock::new(ratio(3, 1), Time::md(100), 2).unwrap();
    // The origin lies 2/3 s after power-on, so earlier instants clamp to it.
    assert_eq!(
        seat.first_edge_at_or_after(Instant::ZERO),
        Some(Time::md(100))
    );
    assert_eq!(
        seat.first_edge_at_or_after(instant(1, 1, 1)),
        Some(Time::md(101))
    );
    assert_eq!(
        seat.first_edge_at_or_after(instant(11, 10, 1)),
        Some(Time::md(102))
    );
    // On the seat's own grid the rule is the identity (T4).
    let own = seat.instant(Time::md(12_345)).unwrap();
    assert_eq!(seat.first_edge_at_or_after(own), Some(Time::md(12_345)));
    // Beyond the horizon of a faster grid there is no edge.
    assert_eq!(
        clock(2, 1).first_edge_at_or_after(instant(u64::MAX, 1, 1)),
        None
    );

    let mut random = Sequence(2);
    for _ in 0..2_000 {
        let (na, nb) = (1 + random.below(1 << 30), 1 + random.below(1 << 30));
        let (da, db) = (1 + random.below(1 << 10), 1 + random.below(1 << 10));
        let ticks = random.below(1 << 40);
        let numerator = u128::from(ticks) * u128::from(da) * u128::from(nb);
        let edge = numerator.div_ceil(u128::from(na) * u128::from(db));
        assert_eq!(
            clock(nb, db)
                .first_edge_at_or_after(instant(ticks, na, da))
                .map(|at| u128::from(at.edge)),
            u64::try_from(edge).ok().map(u128::from)
        );
    }
}

/// The turn order is the merge of the seats' field starts by `(instant,
/// index)`, computed here without the bench.
fn merged(seats: &[(u64, u64, u64)], turns: usize) -> Vec<u8> {
    let mut starts = vec![0_u64; seats.len()];
    (0..turns)
        .map(|_| {
            let mut best = 0;
            for next in 1..seats.len() {
                let (n, d, _) = seats[next];
                let (bn, bd, _) = seats[best];
                if u128::from(starts[next]) * u128::from(d) * u128::from(bn)
                    < u128::from(starts[best]) * u128::from(bd) * u128::from(n)
                {
                    best = next;
                }
            }
            starts[best] += seats[best].2;
            u8::try_from(best).unwrap()
        })
        .collect()
}

#[test]
fn the_turn_order_is_a_pure_function_of_the_rates() {
    let mut random = Sequence(3);
    for case in 0..300 {
        let seats: Vec<_> = (0..2 + case % 3)
            .map(|_| {
                (
                    1_000 + random.below(1 << 28),
                    1 + random.below(1 << 10),
                    1 + random.below(1 << 20),
                )
            })
            .collect();
        let make = || {
            bench(
                seats.iter().map(|&(n, d, f)| Pulse::new(n, d, f)).collect(),
                InputRouter::default(),
            )
        };
        let expected = merged(&seats, 200);
        let (mut first, mut second) = (make(), make());
        assert_eq!(order(&mut first, 200), expected, "{seats:?}");
        // The same turns in two groups.
        let mut split = order(&mut second, 71);
        split.extend(order(&mut second, 129));
        assert_eq!(split, expected);
        assert_eq!(states(&first), states(&second));

        // Nobody is more than one field ahead of the least advanced seat.
        let (_, least) = first.next_turn().unwrap();
        for (index, seat) in first.seats() {
            let start = Time::md(seat.cut.edge - seat.field);
            if seat.cut.edge > 1_000 {
                assert!(first.clock(index).unwrap().instant(start).unwrap() <= least);
            }
        }
    }
}

#[test]
fn a_tie_goes_to_the_lowest_seat_and_shares_one_sample() {
    // One second per field on both, on different grids.
    let mut bench = bench(
        vec![Pulse::new(7, 1, 7), Pulse::new(500, 5, 100)],
        InputRouter::new(vec![Route::Mirror {
            seats: vec![(A, 0), (B, 1)],
        }]),
    );
    let mut host = Host::default();
    let seats: Vec<_> = (0..6)
        .map(|_| bench.step(&mut host).unwrap().seat)
        .collect();
    assert_eq!(seats, [A, B, A, B, A, B]);
    let due = || vec![A, B];
    assert_eq!(
        host.asked,
        [
            (instant(0, 1, 1), due()),
            (instant(1, 1, 1), due()),
            (instant(2, 1, 1), due()),
        ]
    );
    let (a, b) = (bench.seat(A).unwrap(), bench.seat(B).unwrap());
    assert_ne!(a.pads[0], 0);
    assert_eq!(a.pads[0], b.pads[1]);
}

#[test]
fn a_phase_delays_a_seat() {
    let seat = || Pulse::new(60, 1, 1);
    let mut late = Bench::power_on(vec![(seat(), 3), (seat(), 0)], InputRouter::default()).unwrap();
    assert_eq!(order(&mut late, 8), [1, 1, 1, 0, 1, 0, 1, 0]);
}

#[test]
fn the_router_sends_mirrors_and_rebinds() {
    let mut swap = PadMap::IDENTITY;
    swap.0[0] = 1 << 8;
    swap.0[8] = 1 | 1 << 3;
    swap.0[1] = 0;
    let router = InputRouter::new(vec![
        Route::Seat { seat: A, port: 1 },
        Route::Mirror {
            seats: vec![(A, 0), (B, 1)],
        },
        Route::Mapped {
            seat: B,
            port: 0,
            map: swap,
        },
        Route::DISCONNECTED,
    ]);
    let pads = |seat, held: &[u16]| {
        router
            .events_for(seat, held)
            .into_iter()
            .map(|event| match event.kind {
                HostEventKind::Pad { port, buttons } if event.at.is_none() => (port, buttons),
                _ => panic!("the router makes unstamped pads"),
            })
            .collect::<Vec<_>>()
    };
    let held = [0x0a5a, 0x0fff, 0b1_0000_0011, 0xffff];
    assert_eq!(pads(A, &held), [(1, 0x0a5a), (0, 0x0fff)]);
    assert_eq!(pads(B, &held), [(1, 0x0fff), (0, 0b1_0000_1001)]);
    // An absent player sends nothing.
    assert_eq!(pads(B, &held[..2]), [(1, 0x0fff)]);
    assert_eq!(pads(B, &[]), []);
    let sources = |seat| {
        router
            .sources(seat)
            .map(|(player, port, map)| (player, port, map.apply(1)))
            .collect::<Vec<_>>()
    };
    assert_eq!(sources(A), [(0, 1, 1), (1, 0, 1)]);
    assert_eq!(sources(B), [(1, 1, 1), (2, 0, 1 << 8)]);
    assert_eq!(PadMap::IDENTITY.apply(0xffff), 0xffff);
}

#[test]
fn a_route_must_name_a_present_seat_and_a_free_port() {
    let one = || vec![(Pulse::new(60, 1, 1), 0)];
    let to = |seat, port| Route::Seat { seat, port };
    assert_eq!(
        Bench::power_on(one(), InputRouter::new(vec![to(B, 0)])).err(),
        Some(PowerOnError::Route(RouteError::NoSuchSeat(B)))
    );
    assert_eq!(
        Bench::power_on(one(), InputRouter::new(vec![to(A, 0), to(A, 0)])).err(),
        Some(PowerOnError::Route(RouteError::Contested(A, 0)))
    );
    assert_eq!(
        Bench::<Pulse>::power_on(Vec::new(), InputRouter::default()).err(),
        Some(PowerOnError::NoSeats)
    );

    let mut bench = Bench::power_on(one(), InputRouter::new(vec![to(A, 0)])).unwrap();
    let route = |player, route| BenchEvent::Route { player, route };
    assert_eq!(
        bench.apply(route(1, to(A, 0))),
        Err(BenchError::Route(RouteError::Contested(A, 0)))
    );
    assert_eq!(
        bench.apply(route(1, to(B, 0))),
        Err(BenchError::Route(RouteError::NoSuchSeat(B)))
    );
    assert_eq!(bench.router().routes(), [to(A, 0)]);
    assert!(bench.log().records().is_empty());
}

#[test]
fn a_port_that_loses_its_source_is_released() {
    let mut bench = bench(vec![Pulse::new(60, 1, 1), Pulse::new(60, 1, 1)], straight());
    order(&mut bench, 2);
    assert_ne!(bench.seat(A).unwrap().pads[0], 0);
    let moved = BenchEvent::Route {
        player: 0,
        route: Route::Seat { seat: A, port: 1 },
    };
    assert_eq!(bench.apply(moved.clone()), Ok(Vec::new()));
    assert_eq!(bench.seat(A).unwrap().pads[0], 0);
    assert_ne!(bench.seat(B).unwrap().pads[0], 0);
    assert_eq!(
        bench.log().records().last(),
        Some(&Record::Bench {
            turn: 2,
            event: moved
        })
    );
}

#[test]
fn a_stop_freezes_the_bench_and_the_next_step_finishes_the_turn() {
    let seats = || vec![Pulse::new(60, 1, 10), Pulse::new(50, 1, 10)];
    let mut plain = bench(seats(), straight());
    let mut stopped = bench(seats(), straight());
    stopped.seat_mut(B).unwrap().pause = Some(4);

    let (mut one, mut two) = (Host::default(), Host::default());
    for _ in 0..2 {
        plain.step(&mut one).unwrap();
    }
    assert_eq!(stopped.step(&mut two).unwrap().end, TurnEnd::Complete);
    let report = stopped.step(&mut two).unwrap();
    assert!(matches!(report.end, TurnEnd::Stopped(_)));
    assert_eq!(stopped.status(), BenchStatus::Interrupted(B));
    assert_eq!(stopped.turns(), 1);
    assert_eq!(stopped.seat(B).unwrap().cut.edge, 1_004);
    assert_eq!(stopped.admit(A, motion(1)), Err(BenchError::MidTurn));
    assert_eq!(
        stopped.apply(BenchEvent::Remove { seat: A }),
        Err(BenchError::MidTurn)
    );

    let asked = two.asked.len();
    let rest = stopped.step(&mut two).unwrap();
    assert_eq!((rest.turn, rest.seat, rest.end), (1, B, TurnEnd::Complete));
    assert_eq!(two.asked.len(), asked);
    for _ in 0..50 {
        plain.step(&mut one).unwrap();
        stopped.step(&mut two).unwrap();
    }
    assert_eq!(states(&plain), states(&stopped));
    assert_eq!(plain.log(), stopped.log());
}

#[test]
fn a_fault_counts_as_a_turn_and_blocks_the_bench() {
    let make = || {
        let mut seats = vec![Pulse::new(60, 1, 10), Pulse::new(60, 1, 10)];
        seats[0].fail_at = Some(1_020);
        bench(seats, InputRouter::default())
    };
    let mut host = Host::default();
    let mut bench = make();
    for _ in 0..2 {
        bench.step(&mut host).unwrap();
    }
    let report = bench.step(&mut host).unwrap();
    assert_eq!(
        (report.seat, report.end),
        (A, TurnEnd::Failed(SeatFault::Reported("halt".to_string())))
    );
    assert_eq!(
        (bench.turns(), bench.status()),
        (3, BenchStatus::Faulted(A))
    );
    assert_eq!(bench.step(&mut host), Err(StepError::Faulted(A)));

    let mut other = make();
    for _ in 0..3 {
        other.step(&mut host).unwrap();
    }
    bench
        .apply(BenchEvent::Reset {
            seat: A,
            kind: ResetKind::PowerOn,
        })
        .unwrap();
    assert_eq!(order(&mut bench, 4), [1, 0, 1, 0]);
    other.apply(BenchEvent::Remove { seat: A }).unwrap();
    assert_eq!(order(&mut other, 3), [1, 1, 1]);
    assert!(other.seat(A).is_none() && other.clock(A).is_some());
    other.apply(BenchEvent::Remove { seat: B }).unwrap();
    assert_eq!(other.step(&mut host), Err(StepError::Empty));
}

#[test]
fn a_seat_that_does_not_advance_is_a_fault() {
    let mut bench = bench(vec![Pulse::new(60, 1, 10)], InputRouter::default());
    bench.seat_mut(A).unwrap().stuck = true;
    assert_eq!(
        bench.step(&mut Host::default()).unwrap().end,
        TurnEnd::Failed(SeatFault::NoProgress)
    );
}

#[test]
fn a_refused_input_is_reported_and_not_logged() {
    let mut bench = bench(
        vec![Pulse::new(60, 1, 10), Pulse::new(50, 1, 10)],
        straight(),
    );
    bench.seat_mut(A).unwrap().refuse = Some(EventError::Full);
    let mut host = Host::default();
    let refused = |seat, reason| vec![Refusal { seat, reason }];
    assert_eq!(
        bench.step(&mut host).unwrap().refused,
        refused(A, RefusalReason::Event(EventError::Full))
    );
    assert!(bench.log().records().is_empty());

    bench.seat_mut(A).unwrap().refuse = None;
    bench.step(&mut host).unwrap();
    // Seat A alone begins a turn at 1/6 s.
    host.stray = Some(B);
    assert_eq!(
        bench.step(&mut host).unwrap().refused,
        refused(B, RefusalReason::NotDue)
    );
}

#[test]
fn replaying_the_log_reproduces_states_order_and_log() {
    let mut random = Sequence(4);
    for _ in 0..50 {
        let seats: Vec<_> = (0..3)
            .map(|_| {
                (
                    30 + random.below(40),
                    1 + random.below(3),
                    1 + random.below(9),
                )
            })
            .collect();
        let make = || {
            bench(
                seats.iter().map(|&(n, d, f)| Pulse::new(n, d, f)).collect(),
                straight(),
            )
        };
        let mut live = make();
        let mut host = Host {
            motion: true,
            ..Host::default()
        };
        let mut turns = Vec::new();
        for turn in 0..90 {
            match turn {
                20 => {
                    let route = Route::Mirror {
                        seats: vec![(A, 1), (SeatIndex(2), 0)],
                    };
                    live.apply(BenchEvent::Route { player: 0, route }).unwrap();
                }
                40 => live.admit(B, motion(77)).unwrap().unwrap(),
                50 => {
                    let kind = ResetKind::Soft;
                    live.apply(BenchEvent::Reset { seat: A, kind }).unwrap();
                }
                70 => {
                    live.apply(BenchEvent::Remove { seat: B }).unwrap();
                }
                _ => {}
            }
            turns.push(live.step(&mut host).unwrap());
        }
        live.admit(A, motion(5)).unwrap().unwrap();

        let mut again = make();
        let mut unasked = Host::default();
        let mut replay = Replay::new(live.log());
        for turn in &turns {
            assert_eq!(&replay.step(&mut again, &mut unasked).unwrap(), turn);
        }
        replay.finish(&mut again).unwrap();
        assert!(unasked.asked.is_empty());
        assert_eq!(states(&live), states(&again));
        assert_eq!(live.log(), again.log());
    }
}

#[test]
fn a_log_that_does_not_fit_the_bench_is_refused() {
    let make = || bench(vec![Pulse::new(60, 1, 10)], straight_one());
    let mut live = make();
    order(&mut live, 5);
    let mut ahead = make();
    order(&mut ahead, 1);
    let mut host = Host::default();
    assert_eq!(
        Replay::new(live.log()).step(&mut ahead, &mut host),
        Err(ReplayError::WrongTurn {
            bench: 1,
            record: 0
        })
    );
    let mut behind = make();
    assert_eq!(
        Replay::new(live.log()).finish(&mut behind),
        Err(ReplayError::WrongTurn {
            bench: 0,
            record: 1
        })
    );
}

fn straight_one() -> InputRouter {
    InputRouter::new(vec![Route::Seat { seat: A, port: 0 }])
}

#[test]
fn route_change_releases_port_and_console_even_on_held_seat_and_on_replay() {
    #[derive(Clone)]
    struct ReleaseSeat {
        inner: Pulse,
        released_ports: Vec<u8>,
        released_console: u32,
    }

    impl ReleaseSeat {
        fn new() -> Self {
            Self {
                inner: Pulse::new(60, 1, 10),
                released_ports: Vec::new(),
                released_console: 0,
            }
        }
    }

    impl Seat for ReleaseSeat {
        fn rate(&self) -> Ratio {
            self.inner.rate()
        }
        fn cut(&self) -> Time {
            self.inner.cut()
        }
        fn identity(&self) -> SeatIdentity {
            self.inner.identity()
        }
        fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
            self.inner.admit(events)
        }
        fn release_port(&mut self, port: u8) -> Result<(), EventError> {
            self.released_ports.push(port);
            Ok(())
        }
        fn release_console(&mut self) -> Result<(), EventError> {
            self.released_console += 1;
            Ok(())
        }
        fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
            self.inner.turn(bound, out)
        }
        fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
            self.inner.checkpoint()
        }
        fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
            self.inner.restore(image)
        }
    }

    let make = || {
        Bench::power_on(
            vec![(ReleaseSeat::new(), 0), (ReleaseSeat::new(), 0)],
            straight(),
        )
        .unwrap()
    };
    let mut live = make();
    let mut host = Host::default();
    live.step(&mut host).unwrap();
    live.apply(BenchEvent::Hold { seats: vec![A] }).unwrap();
    // Move player 0 off held seat A onto seat B port 1: A loses port 0 and player 0.
    live.apply(BenchEvent::Route {
        player: 0,
        route: Route::Seat { seat: B, port: 1 },
    })
    .unwrap();
    let held_a = live.seat(A).unwrap();
    assert_eq!(held_a.released_ports, [0]);
    assert_eq!(held_a.released_console, 1);
    let running_b = live.seat(B).unwrap();
    assert!(running_b.released_ports.is_empty());
    assert_eq!(running_b.released_console, 0);

    // Replay reproduces the exact same releases on the held seat.
    let mut again = make();
    let mut replay = Replay::new(live.log());
    replay.step(&mut again, &mut host).unwrap();
    replay.finish(&mut again).unwrap();
    let replayed_a = again.seat(A).unwrap();
    assert_eq!(replayed_a.released_ports, [0]);
    assert_eq!(replayed_a.released_console, 1);
}

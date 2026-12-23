// SPDX-License-Identifier: MPL-2.0
//! Cables: the lockstep reference against a fused model, the speculative
//! schedule against the reference, and latency mutants.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
};

use super::*;

const C: SeatIndex = SeatIndex(2);
const EXT: ConnectorName = ConnectorName(*b"ext\0\0\0\0\0");
const AUX: ConnectorName = ConnectorName(*b"aux\0\0\0\0\0");
const LINE: ConnectorName = ConnectorName(*b"line\0\0\0\0");
const FIELD: u64 = 500;

/// A console that computes on every tick, drives its connector at ticks its
/// own state chooses, and mixes in what arrives with the tick of arrival. One
/// arrival a tick early or late changes everything after it.
#[derive(Clone)]
struct Node {
    cut: Time,
    state: u64,
    input: u64,
    pads: u16,
    /// Drive about once in this many ticks.
    busy: u64,
    /// Yield after a drive.
    yields: bool,
    /// Stop once, or fail until reset, at this edge.
    stop_at: Option<u64>,
    fail_at: Option<u64>,
    mute: bool,
    /// Both connectors lead here: what it drives leaves on the first cable.
    port: Port,
    /// Work done, for comparing schedules. Not state.
    turns: u32,
    restores: u32,
}

#[derive(Clone, Default)]
struct Port {
    arrivals: VecDeque<(Time, u64)>,
    drives: Vec<(Time, u64)>,
}

impl LinkEnd for Port {
    fn deliver(&mut self, at: Time, value: u64) {
        let last = self.arrivals.back();
        assert!(
            last.is_none_or(|last| last.0.edge <= at.edge),
            "out of order"
        );
        self.arrivals.push_back((at, value));
    }

    fn take_drives(&mut self, out: &mut Vec<(Time, u64)>) {
        out.append(&mut self.drives);
    }
}

impl Node {
    fn new(seed: u64, busy: u64) -> Self {
        Self {
            cut: Time::md(1_000 * seed),
            state: mix(seed),
            input: 0xff,
            pads: 0,
            busy,
            yields: true,
            stop_at: None,
            fail_at: None,
            mute: false,
            port: Port::default(),
            turns: 0,
            restores: 0,
        }
    }

    /// One tick. Returns the level it drives, if it does.
    fn tick(&mut self, arrival: Option<u64>) -> Option<u64> {
        if let Some(value) = arrival {
            self.input = value;
            self.state = mix(self.state ^ value << 8 ^ 1);
        }
        self.state = mix(self.state.wrapping_add(self.input ^ u64::from(self.pads)));
        self.cut.edge += 1;
        (self.state % self.busy == 0).then_some(self.state >> 32 & 0xff)
    }
}

impl Seat for Node {
    fn rate(&self) -> Ratio {
        ratio(1_000, 1)
    }

    fn cut(&self) -> Time {
        self.cut
    }

    fn identity(&self) -> SeatIdentity {
        SeatIdentity {
            system: "node".to_string(),
            media: [0; 32],
            options: [0; 32],
            law: [0; 16],
        }
    }

    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        for event in events {
            match event.kind {
                HostEventKind::Pad { buttons, .. } => self.pads = buttons,
                HostEventKind::Reset(_) => {
                    self.state = 1;
                    self.fail_at = None;
                    self.port = Port::default();
                }
                _ => return Err(EventError::Unsupported),
            }
        }
        Ok(())
    }

    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
        self.turns += 1;
        let target = match bound {
            TurnBound::Field => self.cut.edge + FIELD,
            TurnBound::Until(target) => target.edge,
        };
        while self.cut.edge < target {
            let now = self.cut;
            if self.stop_at == Some(now.edge) {
                self.stop_at = None;
                return TurnOutcome::Stopped(StopReason {
                    cut: now,
                    stops: Vec::new(),
                    device_errors: Vec::new(),
                    step_pending: false,
                    field_target: now,
                    field_finalized: false,
                });
            }
            if self.fail_at == Some(now.edge) {
                return TurnOutcome::Failed(SeatFault::Reported("halt".to_string()));
            }
            let mut arrival = None;
            while let Some(&(at, value)) = self.port.arrivals.front() {
                assert!(at.edge >= now.edge, "an arrival in the past");
                if at.edge > now.edge {
                    break;
                }
                arrival = Some(value);
                self.port.arrivals.pop_front();
            }
            if let Some(level) = self.tick(arrival) {
                self.port.drives.push((now, level));
                let sample = i16::try_from(level).unwrap();
                out.outputs().audio.push(PcmBatch {
                    first: now.edge,
                    rate: ratio(1_000, 1),
                    frames: &[[sample; 2]],
                });
                if self.yields && bound != TurnBound::Field {
                    return TurnOutcome::Yielded(self.cut);
                }
            }
        }
        self.port.drives.retain(|_| bound != TurnBound::Field);
        TurnOutcome::Reached
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        assert!(self.port.arrivals.is_empty(), "a value left in the seat");
        if self.mute {
            return Err(StateError::Unsupported);
        }
        let words = [self.cut.edge, self.state, self.input, self.pads.into()];
        Ok(SeatImage(
            words.iter().flat_map(|word| word.to_be_bytes()).collect(),
        ))
    }

    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        self.restores += 1;
        let words = words::<4>(&image.0).ok_or(StateError::Invalid)?;
        [self.cut.edge, self.state, self.input] = [words[0], words[1], words[2]];
        self.pads = u16::try_from(words[3]).map_err(|_| StateError::Invalid)?;
        self.port = Port::default();
        Ok(())
    }

    fn rearm(&mut self, stop: &StopReason) {
        self.stop_at = Some(stop.cut.edge);
    }

    fn link_end(&mut self, connector: ConnectorName) -> Option<&mut dyn LinkEnd> {
        if connector == EXT || connector == AUX {
            Some(&mut self.port)
        } else {
            None
        }
    }
}

fn words<const N: usize>(bytes: &[u8]) -> Option<[u64; N]> {
    if bytes.len() != N * 8 {
        return None;
    }
    let mut words = [0; N];
    for (word, bytes) in words.iter_mut().zip(bytes.chunks_exact(8)) {
        *word = u64::from_be_bytes(bytes.try_into().ok()?);
    }
    Some(words)
}

/// A shared wire that every end hears, its driver included. With a beat it is
/// a hub that also changes the wire by itself.
#[derive(Clone)]
struct Bus {
    latency: u64,
    slice: u64,
    beat: Option<u64>,
    levels: [u64; 4],
    wire: u64,
    beats: u64,
}

impl Bus {
    const fn new(latency: u64, slice: u64, beat: Option<u64>) -> Self {
        Self {
            latency,
            slice,
            beat,
            levels: [0xff; 4],
            wire: 0xff,
            beats: 0,
        }
    }
}

impl Cable for Bus {
    fn kind(&self) -> [u8; 8] {
        *b"test-bus"
    }

    fn revision(&self) -> u32 {
        1
    }

    fn latency(&self) -> NonZeroU64 {
        NonZeroU64::new(self.latency).unwrap()
    }

    fn slice(&self) -> NonZeroU64 {
        NonZeroU64::new(self.slice).unwrap()
    }

    fn accepts(&self, clocks: &[SeatClock]) -> bool {
        clocks.iter().all(|clock| clock.rate() == ratio(1_000, 1))
    }

    fn deadline(&self) -> Option<u64> {
        self.beat.map(|beat| beat * (self.beats + 1))
    }

    fn settle(&mut self, at: u64, driven: &[(u8, u64)], out: &mut Levels) {
        for &(end, level) in driven {
            self.levels[usize::from(end)] = level;
        }
        if self.deadline() == Some(at) {
            self.beats += 1;
        }
        let wire = self.levels.iter().fold(self.beats & 0xff, |a, b| a ^ b);
        if wire != self.wire {
            self.wire = wire;
            out.extend((0..4).map(|end| (end, wire)));
        }
    }

    fn save(&self) -> Vec<u8> {
        let [a, b, c, d] = self.levels;
        [a, b, c, d, self.wire, self.beats]
            .iter()
            .flat_map(|word| word.to_be_bytes())
            .collect()
    }

    fn restore(&mut self, state: &[u8]) -> Result<(), StateError> {
        let [a, b, c, d, wire, beats] = words(state).ok_or(StateError::Invalid)?;
        self.levels = [a, b, c, d];
        (self.wire, self.beats) = (wire, beats);
        Ok(())
    }
}

/// The bus puts a level on four ends; the ends without a seat are outside.
fn fitting(bus: Bus, seats: &[SeatIndex], recorded: bool) -> Fitting {
    let mut ends: Vec<_> = seats
        .iter()
        .map(|&seat| CableEnd::Seat {
            seat,
            connector: EXT,
        })
        .collect();
    ends.resize(
        4,
        CableEnd::Outside {
            name: LINE,
            recorded,
        },
    );
    Fitting {
        cable: Box::new(bus),
        ends,
    }
}

fn nodes(count: u64, busy: u64) -> Vec<Node> {
    (1..=count).map(|seed| Node::new(seed, busy)).collect()
}

fn linked(nodes: Vec<Node>, bus: Bus) -> Bench<Node> {
    let seats: Vec<_> = (0..=u8::MAX).map(SeatIndex).take(nodes.len()).collect();
    Bench::power_on_with(
        nodes.into_iter().map(|node| (node, 0)).collect(),
        vec![fitting(bus, &seats, true)],
        straight(),
    )
    .unwrap()
}

/// The same machines and cable, one tick at a time on one clock.
fn fused(nodes: &mut [Node], bus: &mut Bus, latency: u64, ticks: u64) {
    let mut wire: BTreeMap<u64, Levels> = BTreeMap::new();
    for now in 0..ticks {
        let arrivals = wire.remove(&now).unwrap_or_default();
        let mut driven = Vec::new();
        for (end, node) in (0..=u8::MAX).zip(&mut *nodes) {
            let arrival = arrivals.iter().find(|level| level.0 == end);
            if let Some(level) = node.tick(arrival.map(|level| level.1)) {
                driven.push((end, level));
            }
        }
        if !driven.is_empty() || bus.deadline() == Some(now) {
            let mut out = Vec::new();
            bus.settle(now, &driven, &mut out);
            if !out.is_empty() {
                wire.insert(now + latency, out);
            }
        }
    }
}

fn machine(node: &Node) -> (u64, u64, u64) {
    (node.cut.edge, node.state, node.input)
}

fn machines(bench: &Bench<Node>) -> Vec<(u64, u64, u64)> {
    bench.seats().map(|(_, node)| machine(node)).collect()
}

/// Records what a seat shows, with the parts that were taken back removed.
#[derive(Default)]
struct Tape {
    shown: Vec<(u64, i16)>,
    mark: usize,
}

impl AudioSink for Tape {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.shown.push((batch.first, batch.frames[0][0]));
    }
}

/// Two sinks cannot both borrow the tape, so effects go nowhere.
struct Reel(Tape, Mute);

impl SeatSink for Reel {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        SeatOutputs {
            audio: &mut self.0,
            effects: &mut self.1,
        }
    }

    fn video(&mut self, _: VideoOut<'_>) {}

    fn mark(&mut self) {
        self.0.mark = self.0.shown.len();
    }

    fn take_back(&mut self) {
        self.0.shown.truncate(self.0.mark);
    }
}

/// A host whose pads change every turn and who keeps what every seat shows.
struct Desk {
    host: Host,
    reels: [Reel; 3],
}

impl Desk {
    fn new() -> Self {
        Self {
            host: Host::default(),
            reels: core::array::from_fn(|_| Reel(Tape::default(), Mute)),
        }
    }

    fn shown(&self) -> Vec<&[(u64, i16)]> {
        self.reels.iter().map(|reel| &reel.0.shown[..]).collect()
    }
}

impl BenchHost for Desk {
    fn sample(&mut self, at: Instant, due: &[SeatIndex]) -> HostSample {
        self.host.sample(at, due)
    }

    fn sink(&mut self, seat: SeatIndex) -> &mut dyn SeatSink {
        &mut self.reels[usize::from(seat.0)]
    }
}

/// Holds every pad up, like the fused model.
struct Still(Silence);

impl BenchHost for Still {
    fn sample(&mut self, _: Instant, _: &[SeatIndex]) -> HostSample {
        HostSample {
            pads: vec![0; 2],
            direct: Vec::new(),
        }
    }

    fn sink(&mut self, _: SeatIndex) -> &mut dyn SeatSink {
        &mut self.0
    }
}

fn run(bench: &mut Bench<Node>, host: &mut dyn BenchHost, turns: usize) {
    for _ in 0..turns {
        assert_eq!(bench.step(host).unwrap().end, TurnEnd::Complete);
    }
}

/// Seats, latency, beat of the hub.
const SHAPES: [(u64, u64, Option<u64>); 6] = [
    (2, 1, None),
    (2, 3, None),
    (3, 2, None),
    (3, 17, None),
    (2, 1, Some(41)),
    (3, 5, Some(113)),
];

/// Run a bench and a fused model of the same shape, whose cables may differ
/// in latency.
fn against_the_fused_model(
    (count, latency, beat): (u64, u64, Option<u64>),
    bench_latency: u64,
    schedule: Schedule,
) -> bool {
    let mut bench = linked(nodes(count, 40), Bus::new(bench_latency, 100, beat));
    bench.set_schedule(schedule);
    let mut same = true;
    for turns in [1, 30] {
        run(&mut bench, &mut Still(Silence::default()), turns);
        let mut alone = nodes(count, 40);
        let mut bus = Bus::new(latency, 100, beat);
        fused(&mut alone, &mut bus, latency, 100 * bench.turns());
        same &= machines(&bench) == alone.iter().map(machine).collect::<Vec<_>>();
        same &= bench.save().unwrap().cables[0].state == bus.save();
    }
    same
}

#[test]
fn both_schedules_are_the_fused_model() {
    for shape in SHAPES {
        for schedule in [Schedule::Lockstep, Schedule::Speculative] {
            assert!(
                against_the_fused_model(shape, shape.1, schedule),
                "{shape:?} {schedule:?}"
            );
        }
    }
}

#[test]
fn a_latency_one_tick_off_is_another_machine() {
    for shape in SHAPES {
        for latency in [shape.1 - 1, shape.1 + 1] {
            if latency == 0 {
                // No such cable: the type refuses it.
                continue;
            }
            for schedule in [Schedule::Lockstep, Schedule::Speculative] {
                assert!(
                    !against_the_fused_model(shape, latency, schedule),
                    "{shape:?} with {latency} {schedule:?}"
                );
            }
        }
    }
}

#[test]
fn the_speculative_schedule_cannot_be_told_from_the_reference() {
    for (count, latency, beat) in SHAPES {
        for (busy, yields) in [(7, true), (90, true), (90, false), (4_000, true)] {
            let mut benches = [Schedule::Lockstep, Schedule::Speculative].map(|schedule| {
                let mut nodes = nodes(count, busy);
                for node in &mut nodes {
                    node.yields = yields;
                }
                let mut bench = linked(nodes, Bus::new(latency, 97, beat));
                bench.set_schedule(schedule);
                (bench, Desk::new())
            });
            for _ in 0..40 {
                let files = benches.each_mut().map(|(bench, desk)| {
                    run(bench, desk, 1);
                    bench.save().unwrap()
                });
                assert_eq!(files[0], files[1], "{count} {latency} {beat:?} {busy}");
            }
            let [(reference, shown), (ahead, also)] = &benches;
            assert_eq!(reference.log(), ahead.log());
            assert_eq!(shown.shown(), also.shown());
            if busy == 4_000 && beat.is_none() {
                let work = |bench: &Bench<Node>| -> u32 {
                    bench.seats().map(|(_, node)| node.turns).sum()
                };
                assert!(work(ahead) * 2 < work(reference));
            }
            if busy == 90 {
                let restores = ahead.seats().map(|(_, node)| node.restores);
                assert!(restores.sum::<u32>() > 0, "nothing was ever taken back");
            }
        }
    }
}

/// A drives for the first time one tick before the last of the turn and
/// yields. The value it causes ends the round just there, a tick earlier than
/// what A was handed. A is in its place and does not run again.
#[test]
fn a_seat_that_yields_at_the_new_end_of_a_round_stays_there() {
    let quiet = 1 << 40;
    let mut alone = Node::new(1, 40);
    let drive = (0..1000).find(|_| alone.tick(None).is_some()).unwrap();
    let [reference, ahead] = [Schedule::Lockstep, Schedule::Speculative].map(|schedule| {
        let nodes = vec![Node::new(1, 40), Node::new(2, quiet)];
        let mut bench = linked(nodes, Bus::new(1, drive + 2, None));
        bench.set_schedule(schedule);
        run(&mut bench, &mut Still(Silence::default()), 1);
        bench
    });
    assert_eq!(machines(&ahead), machines(&reference));
    // One run up to the drive and one tick with its echo, for both.
    let work = ahead.seats().map(|(_, node)| (node.turns, node.restores));
    assert_eq!(work.collect::<Vec<_>>(), [(2, 0); 2]);
}

#[test]
fn a_seat_on_two_cables_hears_both_in_order_of_time() {
    let [reference, ahead] = [Schedule::Lockstep, Schedule::Speculative].map(|schedule| {
        let mut far = fitting(Bus::new(5, 100, Some(31)), &[B, C], true);
        far.ends[0] = CableEnd::Seat {
            seat: B,
            connector: AUX,
        };
        let mut bench = Bench::power_on_with(
            nodes(3, 9).into_iter().map(|node| (node, 0)).collect(),
            vec![fitting(Bus::new(8, 100, None), &[A, B], true), far],
            straight(),
        )
        .unwrap();
        assert_eq!(bench.component(A), [A, B, C]);
        bench.set_schedule(schedule);
        let mut desk = Desk::new();
        run(&mut bench, &mut desk, 40);
        (bench.save().unwrap(), desk)
    });
    assert_eq!(reference.0, ahead.0);
    assert_eq!(reference.1.shown(), ahead.1.shown());
}

#[test]
fn a_component_takes_its_turn_whole_beside_an_unlinked_seat() {
    let mut bench = Bench::power_on_with(
        nodes(3, 50).into_iter().map(|node| (node, 0)).collect(),
        vec![fitting(Bus::new(2, 200, None), &[A, C], true)],
        straight(),
    )
    .unwrap();
    assert_eq!(bench.component(A), [A, C]);
    assert_eq!(bench.component(C), [A, C]);
    assert_eq!(bench.component(B), [B]);
    let mut host = Host::default();
    let order: Vec<_> = (0..8)
        .map(|_| bench.step(&mut host).unwrap().seat.0)
        .collect();
    // 200 ticks against 500.
    assert_eq!(order, [0, 1, 0, 0, 1, 0, 0, 0]);
    assert_eq!(host.asked[0].1, [A, B, C]);
    assert_eq!(host.asked[1].1, [A, C]);

    // Held whole, or not at all. The cable never learns of the wait.
    let hold = |seats| BenchEvent::Hold { seats };
    assert_eq!(bench.apply(hold(vec![A])), Err(BenchError::NotAComponent));
    let mut plain = linked(nodes(2, 50), Bus::new(2, 200, None));
    let mut waited = Bench::power_on_with(
        nodes(3, 50).into_iter().map(|node| (node, 0)).collect(),
        vec![fitting(Bus::new(2, 200, None), &[A, B], true)],
        InputRouter::default(),
    )
    .unwrap();
    let still = &mut Still(Silence::default());
    run(&mut plain, still, 12);
    run(&mut waited, still, 6);
    waited.apply(hold(vec![A, B])).unwrap();
    run(&mut waited, still, 9);
    waited
        .apply(BenchEvent::Release { seats: vec![A, B] })
        .unwrap();
    while waited.seat(A).unwrap().cut != plain.seat(A).unwrap().cut {
        run(&mut waited, still, 1);
    }
    assert_eq!(machines(&waited)[..2], machines(&plain)[..]);

    // A cabled seat stays where it is.
    let image = waited.seat_mut(C).unwrap().checkpoint().unwrap();
    let import = BenchEvent::Import { seat: A, image };
    assert_eq!(waited.apply(import), Err(BenchError::Cabled(A)));
    let remove = BenchEvent::Remove { seat: B };
    assert_eq!(waited.apply(remove), Err(BenchError::Cabled(B)));
}

#[test]
fn a_cable_that_does_not_fit_is_refused() {
    let try_fit = |phases: [u64; 2], fittings| {
        Bench::power_on_with(
            nodes(2, 50).into_iter().zip(phases).collect(),
            fittings,
            straight(),
        )
        .err()
    };
    let bus = || Bus::new(1, 100, None);
    let refused = |cable, error| Some(PowerOnError::Cable(cable, error));
    let good = || fitting(bus(), &[A, B], true);
    assert_eq!(try_fit([3, 3], vec![good()]), None);
    assert_eq!(
        try_fit([0, 1], vec![good()]),
        refused(0, CableError::UnequalClocks)
    );
    assert_eq!(
        try_fit([0; 2], vec![good(), fitting(bus(), &[B], true)]),
        refused(1, CableError::Taken)
    );
    assert_eq!(
        try_fit([0; 2], vec![fitting(bus(), &[], true)]),
        refused(0, CableError::Loose)
    );
    assert_eq!(
        try_fit([0; 2], vec![fitting(bus(), &[A, C], true)]),
        refused(0, CableError::NoSuchConnector)
    );
    let mut other = good();
    other.ends[0] = CableEnd::Seat {
        seat: A,
        connector: LINE,
    };
    assert_eq!(
        try_fit([0; 2], vec![other]),
        refused(0, CableError::NoSuchConnector)
    );
}

#[test]
fn a_stop_inside_a_turn_changes_nothing() {
    for schedule in [Schedule::Lockstep, Schedule::Speculative] {
        let shape = || linked(nodes(3, 60), Bus::new(3, 250, Some(70)));
        let (mut plain, mut host) = (shape(), Desk::new());
        run(&mut plain, &mut host, 12);

        let (mut stopped, mut desk) = (shape(), Desk::new());
        stopped.set_schedule(schedule);
        stopped.seat_mut(B).unwrap().stop_at = Some(2_000 + 1_111);
        run(&mut stopped, &mut desk, 4);
        let start = stopped.next_turn().unwrap().1;
        let report = stopped.step(&mut desk).unwrap();
        // Speculation meets the stop, takes the round back and arms it again
        // for lockstep to report.
        assert!(matches!(report.end, TurnEnd::Stopped(_)));
        assert_eq!(stopped.status(), BenchStatus::Interrupted(B));
        assert_eq!(stopped.seat(B).unwrap().cut, Time::md(3_111));
        assert_eq!(stopped.save(), Err(SaveError::MidTurn));
        // Peers are within the latency.
        let at = |seat| stopped.seat(seat).unwrap().cut.edge;
        assert!((at(A) - 1_000).abs_diff(1_111) <= 3);
        assert!((at(C) - 3_000).abs_diff(1_111) <= 3);
        let report = stopped.step(&mut desk).unwrap();
        assert_eq!((report.turn, report.start), (4, start));
        assert_eq!(report.end, TurnEnd::Complete);
        run(&mut stopped, &mut desk, 7);
        assert_eq!(stopped.save().unwrap(), plain.save().unwrap());
        assert_eq!(desk.shown(), host.shown());
    }
}

#[test]
fn a_component_finishes_its_turn_after_the_failed_seat_is_reset() {
    let broken = |schedule| {
        let mut nodes = nodes(2, 30);
        nodes[1].fail_at = Some(2_000 + 333);
        let mut bench = linked(nodes, Bus::new(4, 100, None));
        bench.set_schedule(schedule);
        bench
    };
    let reset = BenchEvent::Reset {
        seat: B,
        kind: ResetKind::PowerOn,
    };
    let files = [Schedule::Lockstep, Schedule::Speculative].map(|schedule| {
        let (mut bench, mut desk) = (broken(schedule), Desk::new());
        run(&mut bench, &mut desk, 3);
        let report = bench.step(&mut desk).unwrap();
        assert!(matches!(
            report.end,
            TurnEnd::Failed(SeatFault::Reported(_))
        ));
        assert_eq!((report.seat, bench.turns()), (B, 4));
        assert_eq!(bench.status(), BenchStatus::Faulted(B));
        // The peer is as far as the latency allows, whatever the schedule.
        assert_eq!(bench.seat(A).unwrap().cut, Time::md(1_337));
        bench.apply(reset.clone()).unwrap();
        // The seats stand apart until the turn is finished.
        assert_eq!(bench.save(), Err(SaveError::MidTurn));
        run(&mut bench, &mut desk, 1);
        let cuts: Vec<_> = bench.seats().map(|(_, node)| node.cut.edge).collect();
        assert_eq!(cuts, [1_400, 2_400]);
        run(&mut bench, &mut desk, 20);

        let mut again = broken(schedule);
        let mut replay = Replay::new(bench.log());
        while again.turns() < bench.turns() {
            replay.step(&mut again, &mut Desk::new()).unwrap();
        }
        assert_eq!(machines(&again), machines(&bench));
        bench.save().unwrap()
    });
    assert_eq!(files[0], files[1]);
}

#[test]
fn a_seat_that_cannot_encode_runs_in_lockstep() {
    let mut plain = linked(nodes(2, 40), Bus::new(2, 100, None));
    let mut bench = linked(nodes(2, 40), Bus::new(2, 100, None));
    bench.set_schedule(Schedule::Speculative);
    bench.seat_mut(B).unwrap().mute = true;
    run(&mut plain, &mut Desk::new(), 20);
    run(&mut bench, &mut Desk::new(), 20);
    assert_eq!(machines(&bench), machines(&plain));
    assert!(bench.seats().all(|(_, node)| node.restores == 0));
}

#[test]
fn a_file_holds_the_values_on_their_way() {
    let shape = || linked(nodes(3, 12), Bus::new(37, 50, Some(90)));
    let mut live = shape();
    let mut desk = Desk::new();
    run(&mut live, &mut desk, 7);
    let file = live.save().unwrap();
    assert!(!file.cables[0].arrivals.is_empty(), "nothing on its way");
    assert_eq!(file.cables[0].run, 350);
    live.take_log();
    run(&mut live, &mut desk, 30);

    let mut other = shape();
    run(&mut other, &mut Desk::new(), 11);
    other
        .load(&BenchFile::decode(&file.encode()).unwrap())
        .unwrap();
    let mut replay = Replay::new(live.log());
    while other.turns() < live.turns() {
        replay.step(&mut other, &mut Desk::new()).unwrap();
    }
    assert_eq!(other.save(), live.save());

    // Parts that do not fit are refused, and a refusal leaves no trace.
    let before = other.save().unwrap();
    let mut refuse = |change: &dyn Fn(&mut BenchFile), error| {
        let mut bad = file.clone();
        change(&mut bad);
        assert_eq!(other.load(&bad), Err(error));
        assert_eq!(other.save().unwrap(), before);
    };
    let apart = LoadError::Inconsistent;
    refuse(&|bad| bad.seats[0].as_mut().unwrap().ticks += 1, apart);
    refuse(&|bad| bad.seats[2].as_mut().unwrap().held = Some(0), apart);
    refuse(&|bad| bad.cables[0].arrivals[0].at = 349, apart);
    refuse(&|bad| bad.cables[0].arrivals[0].end = 9, apart);
    refuse(&|bad| bad.cables[0].outside.push((0, 1)), apart);
    let cable = LoadError::Cable {
        cable: 0,
        error: StateError::Invalid,
        undone: true,
    };
    refuse(&|bad| bad.cables[0].state.truncate(3), cable);
}

#[test]
fn what_arrives_from_outside_is_in_the_log_or_the_bench_says_so() {
    let shape = |recorded| {
        Bench::power_on_with(
            nodes(2, 60).into_iter().map(|node| (node, 0)).collect(),
            vec![fitting(Bus::new(2, 100, None), &[A, B], recorded)],
            straight(),
        )
        .unwrap()
    };
    let event = |end, value| BenchEvent::Outside {
        cable: 0,
        end,
        value,
    };
    let mut live = shape(true);
    let mut quiet = shape(true);
    assert_eq!(
        live.apply(event(1, 0)),
        Err(BenchError::NoOutsideEnd { cable: 0, end: 1 })
    );
    for turn in 0..20 {
        live.apply(event(3, turn)).unwrap();
        // The last value of a cut counts.
        live.apply(event(2, 9)).unwrap();
        live.apply(event(2, turn * 5)).unwrap();
        run(&mut live, &mut Desk::new(), 1);
        run(&mut quiet, &mut Desk::new(), 1);
    }
    live.apply(event(2, 0x5a)).unwrap();
    assert_ne!(machines(&live), machines(&quiet));
    assert_eq!(live.save().unwrap().cables[0].outside, [(2, 0x5a)]);

    let start = MovieStart::PowerOn { router: straight() };
    let movie = BenchMovie {
        end: live.turns(),
        log: live.take_log(),
        ..BenchMovie::new(super::movie::bound(live.identity()), start)
    };
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut again = shape(true);
    again.set_schedule(Schedule::Speculative);
    let mut replay = movie.play(&mut again).unwrap();
    while again.turns() < movie.end {
        replay.step(&mut again, &mut Desk::new()).unwrap();
    }
    replay.finish(&mut again).unwrap();
    assert_eq!(again.save(), live.save());

    let mut open = shape(false);
    assert!(live.identity().replayable() && !open.identity().replayable());
    open.apply(event(2, 1)).unwrap();
    assert!(open.log().records().is_empty());
    assert!(matches!(
        movie.play(&mut open),
        Err(PlayError::NotReplayable)
    ));
}

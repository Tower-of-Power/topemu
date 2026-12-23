// SPDX-License-Identifier: MPL-2.0
//! Lining machines up: hold, release and import.

use super::*;

const C: SeatIndex = SeatIndex(2);

fn hold(seat: SeatIndex) -> BenchEvent {
    BenchEvent::Hold { seats: vec![seat] }
}

fn release(seat: SeatIndex) -> BenchEvent {
    BenchEvent::Release { seats: vec![seat] }
}

fn instants(bench: &Bench<Pulse>) -> Vec<Instant> {
    bench
        .seats()
        .map(|(index, seat)| bench.clock(index).unwrap().instant(seat.cut).unwrap())
        .collect()
}

fn three() -> Bench<Pulse> {
    bench(
        vec![
            Pulse::new(60, 1, 10),
            Pulse::new(50, 1, 10),
            Pulse::new(472_500_000, 11, 700_000),
        ],
        straight(),
    )
}

#[test]
fn a_held_seat_waits_and_goes_on_beside_the_others() {
    let mut bench = three();
    order(&mut bench, 7);
    let before = instants(&bench);
    let stood = bench.seat(B).unwrap().cut.edge;
    let state = bench.seat(B).unwrap().state;

    bench.apply(hold(B)).unwrap();
    assert!(bench.is_held(B) && !bench.is_held(A));
    let ran = order(&mut bench, 40);
    assert!(!ran.contains(&1));
    let waiting = bench.seat(B).unwrap();
    assert_eq!((waiting.cut.edge, waiting.state), (stood, state));
    assert_eq!(bench.admit(B, motion(1)), Err(BenchError::Held(B)));

    let (due, now) = bench.next_turn().unwrap();
    let others = instants(&bench);
    bench.apply(release(B)).unwrap();
    let after = instants(&bench);
    // Only the held seat moved, to its first own edge at or after now.
    assert_eq!((after[0], after[2]), (others[0], others[2]));
    assert!(after[1] >= now && before[1] < now);
    let clock = bench.clock(B).unwrap();
    let ticks = clock.instant(Time::md(stood)).unwrap().ticks();
    assert!(clock.at_ticks(ticks - 1) < now);
    // Whoever was due still is, unless the released seat ties with it.
    let (next, at) = bench.next_turn().unwrap();
    assert_eq!(at, now);
    assert_eq!(next, if after[1] == now { due.min(B) } else { due });
}

#[test]
fn equal_grids_tie_after_a_release_and_the_lowest_seat_goes_first() {
    let seat = || Pulse::new(60, 1, 1);
    let mut bench = bench(vec![seat(), seat()], InputRouter::default());
    bench.apply(hold(A)).unwrap();
    assert_eq!(order(&mut bench, 5), [1; 5]);
    bench.apply(release(A)).unwrap();
    assert_eq!(order(&mut bench, 4), [0, 1, 0, 1]);
}

#[test]
fn a_hold_without_a_turn_changes_nothing() {
    let mut toggled = three();
    let mut plain = three();
    let mut random = Sequence(5);
    for _ in 0..200 {
        let turns = usize::try_from(random.below(4)).unwrap();
        assert_eq!(order(&mut toggled, turns), order(&mut plain, turns));
        for seat in [A, B, C] {
            let clocks = [A, B, C].map(|seat| *toggled.clock(seat).unwrap());
            toggled.apply(hold(seat)).unwrap();
            toggled.apply(release(seat)).unwrap();
            assert_eq!(clocks, [A, B, C].map(|seat| *toggled.clock(seat).unwrap()));
        }
        assert_eq!(toggled.next_turn(), plain.next_turn());
    }
    assert_eq!(instants(&toggled), instants(&plain));
}

#[test]
fn the_seat_that_was_due_stays_due_unless_a_turn_was_taken() {
    let mut bench = three();
    assert_eq!(order(&mut bench, 2), [0, 1]);
    let (due, at) = bench.next_turn().unwrap();
    assert_eq!(due, C);
    let before = instants(&bench);
    // Everyone else is ahead of C, and C is not moved to them.
    bench.apply(hold(C)).unwrap();
    assert!(bench.next_turn().unwrap().1 > at);
    bench.apply(release(C)).unwrap();
    assert_eq!(bench.next_turn(), Some((C, at)));
    assert_eq!(instants(&bench), before);

    bench.apply(hold(C)).unwrap();
    order(&mut bench, 1);
    let (_, now) = bench.next_turn().unwrap();
    bench.apply(release(C)).unwrap();
    assert!(instants(&bench)[2] >= now);

    // The same for a seat released because the last running one was removed.
    let mut bench = three();
    order(&mut bench, 2);
    let before = instants(&bench);
    bench.apply(hold(C)).unwrap();
    bench.apply(BenchEvent::Remove { seat: A }).unwrap();
    bench.apply(BenchEvent::Remove { seat: B }).unwrap();
    assert!(!bench.is_held(C));
    assert_eq!(instants(&bench), before[2..]);
}

#[test]
fn a_held_machine_can_still_be_loaded_and_reset_in_its_place() {
    let mut donor = three();
    order(&mut donor, 40);
    let image = donor.seat_mut(B).unwrap().checkpoint().unwrap();
    let mut bench = three();
    order(&mut bench, 5);
    bench.apply(hold(B)).unwrap();
    let place = instants(&bench);
    bench.apply(BenchEvent::Import { seat: B, image }).unwrap();
    assert_eq!(bench.seat(B).unwrap().state, donor.seat(B).unwrap().state);
    assert_eq!(instants(&bench), place);
    bench
        .apply(BenchEvent::Reset {
            seat: B,
            kind: ResetKind::PowerOn,
        })
        .unwrap();
    assert_eq!(instants(&bench), place);
    assert!(bench.is_held(B));
}

#[test]
fn a_component_is_held_whole_and_never_the_last_one() {
    let mut bench = three();
    let mut refuse = |event: BenchEvent, error| {
        assert_eq!(bench.apply(event), Err(error));
        assert!(bench.log().records().is_empty());
    };
    let both = |seats: &[SeatIndex]| BenchEvent::Hold {
        seats: seats.to_vec(),
    };
    refuse(both(&[]), BenchError::NotAComponent);
    refuse(both(&[A, B]), BenchError::NotAComponent);
    refuse(hold(SeatIndex(3)), BenchError::NoSuchSeat(SeatIndex(3)));
    refuse(release(A), BenchError::NotHeld(A));
    bench.apply(hold(A)).unwrap();
    bench.apply(hold(C)).unwrap();
    assert_eq!(bench.apply(hold(A)), Err(BenchError::Held(A)));
    assert_eq!(bench.apply(hold(B)), Err(BenchError::LastRunning));
    // Swapping the side that runs is two events at one cut.
    bench.apply(release(A)).unwrap();
    bench.apply(hold(B)).unwrap();
    assert_eq!(order(&mut bench, 2), [0, 0]);
}

#[test]
fn one_field_of_one_side_leaves_the_other_beside_it() {
    let mut bench = three();
    order(&mut bench, 9);
    let edges = |bench: &Bench<Pulse>| {
        bench
            .seats()
            .map(|(_, seat)| seat.cut.edge)
            .collect::<Vec<_>>()
    };
    let before = edges(&bench);
    for seat in [A, C] {
        bench.apply(hold(seat)).unwrap();
    }
    assert_eq!(order(&mut bench, 1), [1]);
    let advanced = *bench.clock(B).unwrap();
    for seat in [A, C] {
        bench.apply(release(seat)).unwrap();
    }
    assert_eq!(
        edges(&bench),
        [
            before[0],
            before[1] + bench.seat(B).unwrap().field,
            before[2]
        ]
    );
    assert_eq!(*bench.clock(B).unwrap(), advanced);
    let (_, now) = bench.next_turn().unwrap();
    assert!(instants(&bench).iter().all(|&at| at >= now));
}

#[test]
fn alternating_holds_stay_exact_at_the_horizon() {
    // Fields of 2^50 ticks at rates near 2^64: the products need all 192 bits
    // and the run ends near the last 64-bit tick.
    let field = 1 << 50;
    let mut bench = bench(
        vec![
            Pulse::new(u64::MAX, u64::MAX - 1, field),
            Pulse::new(u64::MAX - 2, u64::MAX - 1, field),
        ],
        InputRouter::default(),
    );
    let mut ran = [0_u64; 2];
    for round in 0..4_000 {
        let waiting = if round % 2 == 0 { A } else { B };
        bench.apply(hold(waiting)).unwrap();
        for seat in order(&mut bench, 3) {
            ran[usize::from(seat)] += 1;
        }
        bench.apply(release(waiting)).unwrap();
        let at = instants(&bench);
        let (_, now) = bench.next_turn().unwrap();
        assert!(at[0] >= now && at[1] >= now);
    }
    assert_eq!(ran, [6_000, 6_000]);
    for (index, seat) in bench.seats() {
        assert_eq!(seat.cut.edge, 1_000 + 6_000 * field);
        // Fields run plus fields waited, and one tick of ceiling per release.
        let ticks = bench
            .clock(index)
            .unwrap()
            .instant(seat.cut)
            .unwrap()
            .ticks();
        let fields = 12_000 * field;
        assert!(
            ticks.abs_diff(fields) <= 4_000 * 4,
            "{ticks} against {fields}"
        );
    }

    // One side cannot wait beyond the horizon of its own grid.
    let mut far = Bench::power_on(
        vec![(Pulse::new(1, 1, 1 << 62), 0), (Pulse::new(4, 1, 1), 0)],
        InputRouter::default(),
    )
    .unwrap();
    far.apply(hold(B)).unwrap();
    order(&mut far, 1);
    assert_eq!(far.apply(release(B)), Err(BenchError::Horizon));
    assert_eq!(
        far.apply(BenchEvent::Remove { seat: A }),
        Err(BenchError::Horizon)
    );
    assert!(far.is_held(B) && far.seat(A).is_some());
}

#[test]
fn removing_the_last_running_seat_releases_the_others() {
    let mut bench = three();
    bench.apply(hold(A)).unwrap();
    bench.apply(hold(C)).unwrap();
    order(&mut bench, 5);
    let (_, now) = bench.next_turn().unwrap();
    bench.apply(BenchEvent::Remove { seat: B }).unwrap();
    assert!(!bench.is_held(A) && !bench.is_held(C));
    let at = instants(&bench);
    // A has an edge at that very instant, C a fraction of a tick later.
    assert_eq!(at[0], now);
    assert!(at[1] > now);
    assert_eq!(order(&mut bench, 2), [0, 2]);
}

#[test]
fn an_import_keeps_the_seat_in_its_place() {
    let mut donor = three();
    order(&mut donor, 60);
    let image = donor.seat_mut(A).unwrap().checkpoint().unwrap();
    let load = |seat, image: &SeatImage| BenchEvent::Import {
        seat,
        image: image.clone(),
    };

    let mut live = three();
    order(&mut live, 8);
    let (place, next) = (instants(&live), live.next_turn());
    live.apply(load(A, &image)).unwrap();
    assert_eq!(live.seat(A).unwrap().state, donor.seat(A).unwrap().state);
    assert_eq!(
        live.seat(A).unwrap().cut.edge,
        donor.seat(A).unwrap().cut.edge
    );
    assert_eq!((instants(&live), live.next_turn()), (place, next));
    order(&mut live, 20);

    // A refused image is undone, and is not in the log.
    let was = states(&live);
    let records = live.log().records().len();
    live.seat_mut(A).unwrap().reject = 1;
    let failed = |undone| BenchError::Import {
        error: StateError::Invalid,
        undone,
    };
    assert_eq!(live.apply(load(A, &image)), Err(failed(true)));
    assert_eq!(states(&live), was);
    assert_eq!(live.log().records().len(), records);

    // A machine that failed and cannot encode may still take a state.
    live.seat_mut(A).unwrap().fail_at = Some(0);
    while live.status() == BenchStatus::Ready {
        live.step(&mut Host::default()).unwrap();
    }
    live.seat_mut(A).unwrap().fail_at = None;
    live.seat_mut(A).unwrap().mute = true;
    live.apply(load(A, &image)).unwrap();
    assert_eq!(live.status(), BenchStatus::Ready);

    // Refusing both ways leaves no known state.
    live.seat_mut(A).unwrap().mute = false;
    live.seat_mut(A).unwrap().reject = 2;
    assert_eq!(live.apply(load(A, &image)), Err(failed(false)));
    assert_eq!(live.status(), BenchStatus::Broken);
    assert_eq!(live.apply(hold(A)), Err(BenchError::Broken));
    assert_eq!(live.admit(B, motion(1)), Err(BenchError::Broken));
    assert_eq!(live.step(&mut Host::default()), Err(StepError::Broken));
}

#[test]
fn replaying_holds_and_imports_reproduces_every_state() {
    let mut donor = three();
    order(&mut donor, 33);
    let image = donor.seat_mut(C).unwrap().checkpoint().unwrap();
    let mut random = Sequence(6);
    for _ in 0..40 {
        let mut live = three();
        let mut host = Host {
            motion: true,
            ..Host::default()
        };
        let mut turns = Vec::new();
        let mut accepted = 0;
        for _ in 0..150 {
            let seat = SeatIndex(u8::try_from(random.below(3)).unwrap());
            let event = match random.below(8) {
                0 | 1 => hold(seat),
                2..=4 => release(seat),
                5 => BenchEvent::Import {
                    seat: C,
                    image: image.clone(),
                },
                _ => BenchEvent::Route {
                    player: 0,
                    route: Route::Seat { seat: A, port: 1 },
                },
            };
            accepted += usize::from(live.apply(event).is_ok());
            turns.push(live.step(&mut host).unwrap());
        }
        assert!(accepted > 30);

        let mut again = three();
        let mut replay = Replay::new(live.log());
        for turn in &turns {
            assert_eq!(&replay.step(&mut again, &mut host).unwrap(), turn);
        }
        assert!(replay.remaining().is_empty());
        replay.finish(&mut again).unwrap();
        assert_eq!(states(&again), states(&live));
        assert_eq!(instants(&again), instants(&live));
        assert_eq!(again.log(), live.log());
    }
}

#[test]
fn a_log_taken_in_pieces_is_the_whole_log() {
    let mut whole = three();
    let mut pieces = three();
    order(&mut whole, 30);
    let mut records = Vec::new();
    for _ in 0..3 {
        // `order` restarts its script, so both benches must split alike.
        order(&mut pieces, 10);
        records.extend(pieces.take_log().records().to_vec());
        assert!(pieces.log().records().is_empty());
    }
    let turns = |records: &[Record]| records.iter().map(Record::turn).collect::<Vec<_>>();
    assert_eq!(turns(&records), turns(whole.log().records()));
}

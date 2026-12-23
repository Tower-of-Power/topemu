// SPDX-License-Identifier: MPL-2.0
//! Early starts (§2.12): turns that begin before the order reaches them give
//! the one-thread run, report by report and record by record.

use super::*;

const C: SeatIndex = SeatIndex(2);

fn pair(change: impl Fn(&mut [Pulse])) -> Bench<Pulse> {
    let mut seats = vec![Pulse::new(60, 1, 10), Pulse::new(60, 1, 10)];
    change(seats.as_mut_slice());
    bench(seats, straight())
}

/// Step both benches together. Every step must give the same report, log,
/// status and samples, and the same machine wherever no turn is ahead.
fn in_step(
    serial: &mut Bench<Pulse>,
    early: &mut Bench<Pulse>,
    hosts: &mut (Host, Host),
    steps: usize,
) {
    for _ in 0..steps {
        let expected = serial.step(&mut hosts.0);
        assert_eq!(early.step(&mut hosts.1), expected);
        assert_eq!(early.log(), serial.log());
        assert_eq!(
            (early.turns(), early.status()),
            (serial.turns(), serial.status())
        );
        assert_eq!(hosts.1.asked, hosts.0.asked);
        for ((index, ours), (_, theirs)) in early.seats().zip(serial.seats()) {
            if !early.is_early(index) {
                assert_eq!(
                    (ours.cut.edge, ours.state, ours.pads),
                    (theirs.cut.edge, theirs.state, theirs.pads),
                    "seat {}",
                    index.0
                );
            }
        }
    }
}

#[test]
fn early_starts_give_the_one_thread_run() {
    // Two seats that always stand together and one that meets them once in
    // six of their fields. A turn that began early has run by the time the
    // bench takes it, or runs only then: the two ends of every arrival order.
    for eager in [false, true] {
        let seats = |eager: bool| {
            let mut seats = vec![
                Pulse::new(60, 1, 10),
                Pulse::new(60, 1, 10),
                Pulse::new(50, 1, 10),
            ];
            for seat in &mut seats {
                seat.eager = eager;
            }
            seats
        };
        let mut serial = bench(seats(false), straight());
        let mut early = bench(seats(eager), straight());
        early.set_early_starts(true);
        let mut hosts = (Host::default(), Host::default());
        hosts.0.motion = true;
        hosts.1.motion = true;

        in_step(&mut serial, &mut early, &mut hosts, 600);

        let begun = |seat| early.seat(seat).unwrap().begun;
        // The lowest seat of an instant takes its turn in place.
        assert_eq!(begun(A), 0);
        assert!(begun(B) > 200, "{}", begun(B));
        assert!(begun(C) > 30, "{}", begun(C));
        assert!(serial.seats().all(|(_, seat)| seat.begun == 0));
    }
}

#[test]
fn a_stop_ahead_of_an_early_turn_leaves_it_waiting() {
    let mut serial = pair(|seats| seats[0].pause = Some(4));
    let mut early = pair(|seats| {
        seats[0].pause = Some(4);
        seats[1].eager = true;
    });
    early.set_early_starts(true);
    let mut hosts = (Host::default(), Host::default());

    in_step(&mut serial, &mut early, &mut hosts, 1);
    assert_eq!(early.status(), BenchStatus::Interrupted(A));
    // The peer has run its field and nobody has heard of it.
    assert!(early.is_early(B) && !early.is_early(A));
    assert_eq!(early.seat(B).unwrap().cut.edge, 1_010);
    assert_eq!(serial.seat(B).unwrap().cut.edge, 1_000);
    assert!(matches!(early.save(), Err(SaveError::MidTurn)));

    // The stopped turn finishes first.
    in_step(&mut serial, &mut early, &mut hosts, 1);
    assert_eq!(early.status(), BenchStatus::Ready);
    assert!(early.is_early(B));
    assert_eq!(early.admit(A, motion(1)), Err(BenchError::MidTurn));

    in_step(&mut serial, &mut early, &mut hosts, 1);
    assert!(!early.any_early());
    assert_eq!(states(&early), states(&serial));
    in_step(&mut serial, &mut early, &mut hosts, 40);
    assert_eq!(states(&early), states(&serial));
}

#[test]
fn a_fault_ahead_of_an_early_turn_can_still_be_cleared() {
    let mut serial = pair(|seats| seats[0].fail_at = Some(1_010));
    let file = serial.save().unwrap();
    let cut = serial.cut().unwrap();
    let mut early = pair(|seats| {
        seats[0].fail_at = Some(1_010);
        seats[1].eager = true;
    });
    early.set_early_starts(true);
    let mut hosts = (Host::default(), Host::default());

    in_step(&mut serial, &mut early, &mut hosts, 1);
    assert_eq!(early.status(), BenchStatus::Faulted(A));
    assert!(early.is_early(B));
    // Nothing reaches the early seat or changes what its turn was given.
    assert_eq!(
        early.apply(BenchEvent::Hold { seats: vec![B] }),
        Err(BenchError::MidTurn)
    );
    assert_eq!(
        early.apply(BenchEvent::Reset {
            seat: B,
            kind: ResetKind::PowerOn,
        }),
        Err(BenchError::MidTurn)
    );
    assert_eq!(
        early.apply(BenchEvent::Route {
            player: 0,
            route: Route::Seat { seat: B, port: 1 },
        }),
        Err(BenchError::MidTurn)
    );
    assert_eq!(early.load(&file), Err(LoadError::MidTurn));
    assert_eq!(early.rewind(&cut, |_, _| Ok(())), Err(LoadError::MidTurn));
    assert_eq!(early.step(&mut hosts.1), Err(StepError::Faulted(A)));
    assert!(early.is_early(B));

    // The way out of the fault reaches the faulted seat alone.
    let reset = BenchEvent::Reset {
        seat: A,
        kind: ResetKind::PowerOn,
    };
    assert_eq!(early.apply(reset.clone()), serial.apply(reset));
    in_step(&mut serial, &mut early, &mut hosts, 41);
    assert!(!early.any_early());
    assert_eq!(states(&early), states(&serial));
}

#[test]
fn a_change_waits_until_no_seat_is_early() {
    let mut bench = pair(|_| {});
    bench.set_early_starts(true);
    let mut host = Host::default();

    bench.step(&mut host).unwrap();
    assert_eq!(bench.status(), BenchStatus::Ready);
    assert!(bench.any_early());
    assert_eq!(bench.admit(A, motion(1)), Err(BenchError::MidTurn));
    assert_eq!(
        bench.apply(BenchEvent::Remove { seat: A }),
        Err(BenchError::MidTurn)
    );
    assert!(matches!(bench.save(), Err(SaveError::MidTurn)));
    assert!(matches!(bench.cut(), Err(SaveError::MidTurn)));

    bench.step(&mut host).unwrap();
    assert!(!bench.any_early());
    assert_eq!(bench.admit(A, motion(1)), Ok(Ok(())));
    bench.save().unwrap();
}

#[test]
fn switching_early_starts_off_keeps_the_turns_that_began() {
    let mut serial = pair(|_| {});
    let mut early = pair(|seats| seats[1].eager = true);
    early.set_early_starts(true);
    let mut hosts = (Host::default(), Host::default());

    in_step(&mut serial, &mut early, &mut hosts, 1);
    early.set_early_starts(false);
    assert!(early.is_early(B));
    in_step(&mut serial, &mut early, &mut hosts, 9);
    assert!(!early.any_early());
    assert_eq!(early.seat(B).unwrap().begun, 1);
    assert_eq!(states(&early), states(&serial));
}

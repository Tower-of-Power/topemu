// SPDX-License-Identifier: MPL-2.0
//! Going back to a cut whose machine states the host kept.

use super::*;

fn two() -> Bench<Pulse> {
    bench(
        vec![Pulse::new(60, 1, 10), Pulse::new(50, 1, 10)],
        straight(),
    )
}

fn keep(bench: &mut Bench<Pulse>) -> (BenchCut, Vec<SeatImage>) {
    let cut = bench.cut().unwrap();
    let images = [A, B].map(|seat| bench.seat_mut(seat).unwrap().checkpoint().unwrap());
    (cut, images.into())
}

fn back(bench: &mut Bench<Pulse>, (cut, images): &(BenchCut, Vec<SeatImage>)) -> u64 {
    bench
        .rewind(cut, |seat, machine| {
            machine.restore(&images[usize::from(seat.0)])
        })
        .unwrap()
}

#[test]
fn a_rewound_bench_goes_on_as_the_one_that_never_left_the_cut() {
    let mut bench = two();
    order(&mut bench, 7);
    bench.apply(BenchEvent::Hold { seats: vec![B] }).unwrap();
    order(&mut bench, 2);
    let kept = keep(&mut bench);
    let file = bench.save().unwrap();
    let log = bench.log().clone();

    bench.apply(BenchEvent::Release { seats: vec![B] }).unwrap();
    bench
        .apply(BenchEvent::Route {
            player: 0,
            route: Route::DISCONNECTED,
        })
        .unwrap();
    order(&mut bench, 9);
    assert_ne!(bench.save().unwrap(), file);

    assert_eq!(back(&mut bench, &kept), 0);
    assert_eq!(bench.save().unwrap(), file);
    assert_eq!(bench.turns(), kept.0.turns());
    assert!(bench.is_held(B));
    assert_eq!(bench.log(), &log);
}

#[test]
fn a_log_handed_over_in_parts_is_cut_at_the_same_record() {
    let mut bench = two();
    order(&mut bench, 3);
    let mut parts = bench.take_log().records().to_vec();
    order(&mut bench, 2);
    let kept = keep(&mut bench);
    let whole: Vec<_> = [&parts[..], bench.log().records()].concat();
    order(&mut bench, 2);
    parts.extend_from_slice(bench.take_log().records());
    order(&mut bench, 2);

    let surplus = usize::try_from(back(&mut bench, &kept)).unwrap();
    assert!(surplus > 0);
    parts.truncate(parts.len() - surplus);
    assert_eq!(parts, whole);
    assert!(bench.log().records().is_empty());
    // The count goes on from the cut.
    order(&mut bench, 2);
    assert_eq!(back(&mut bench, &kept), 0);
    assert!(bench.log().records().is_empty());
}

#[test]
fn a_rewind_refuses_other_seats_and_breaks_on_a_wrong_machine() {
    let mut bench = two();
    order(&mut bench, 4);
    let kept = keep(&mut bench);
    order(&mut bench, 4);
    let stood = states(&bench);
    let lost = bench.rewind(&kept.0, |_, _| Ok(()));
    assert!(matches!(
        lost,
        Err(LoadError::Restore {
            seat: A,
            error: StateError::Incompatible,
            undone: false
        })
    ));
    assert_eq!(states(&bench), stood);
    assert_eq!(bench.status(), BenchStatus::Broken);

    let mut bench = two();
    let kept = keep(&mut bench);
    bench.apply(BenchEvent::Remove { seat: B }).unwrap();
    let refused = bench.rewind(&kept.0, |_, _| panic!("nothing may move"));
    assert_eq!(refused, Err(LoadError::Presence(B)));
    assert_eq!(bench.status(), BenchStatus::Ready);

    let mut bench = two();
    let kept = keep(&mut bench);
    bench.seat_mut(A).unwrap().pause = Some(3);
    order(&mut bench, 1);
    let refused = bench.rewind(&kept.0, |_, _| panic!("nothing may move"));
    assert_eq!(refused, Err(LoadError::MidTurn));
}

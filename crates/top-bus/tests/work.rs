// SPDX-License-Identifier: MPL-2.0
//! The executors of `top_bus::work`.

use core::sync::atomic::{AtomicUsize, Ordering};

use std::panic::{AssertUnwindSafe, catch_unwind};

use top_bus::work::{Job, Serial, Shuffled, Workers};

/// The order in which eight jobs ran.
fn order(workers: &dyn Workers) -> [usize; 8] {
    let clock = AtomicUsize::new(0);
    let mut turns = [usize::MAX; 8];
    let mut jobs: Vec<_> = turns
        .iter_mut()
        .map(|turn| {
            let clock = &clock;
            move || {
                assert_eq!(*turn, usize::MAX, "a job ran twice");
                *turn = clock.fetch_add(1, Ordering::Relaxed);
            }
        })
        .collect();
    let mut batch: Vec<&mut Job<'_>> = jobs.iter_mut().map(|job| job as _).collect();
    workers.run(&mut batch);
    drop(batch);
    drop(jobs);
    turns
}

#[test]
fn serial_runs_in_order() {
    assert_eq!(order(&Serial), [0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(Serial.width(), 1);
}

#[test]
fn shuffled_runs_each_job_once_in_a_fixed_other_order() {
    let mut orders = Vec::new();
    for seed in 0..8 {
        let workers = Shuffled { seed, width: 8 };
        let turns = order(&workers);
        assert_eq!(turns, order(&workers), "the seed fixes the order");
        assert_ne!(turns, order(&Serial));
        let mut sorted = turns;
        sorted.sort_unstable();
        assert_eq!(sorted, [0, 1, 2, 3, 4, 5, 6, 7]);
        orders.push(turns);
    }
    orders.sort_unstable();
    orders.dedup();
    assert!(orders.len() > 1, "the seed changes the order");
}

/// The panic reaches the caller, and what had not started is left out.
#[test]
fn a_panic_in_a_job_ends_the_batch() {
    let ran = AtomicUsize::new(0);
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let mut first = || {
            ran.fetch_add(1, Ordering::Relaxed);
        };
        let mut second = || panic!("the second job fails");
        let mut third = || {
            ran.fetch_add(1, Ordering::Relaxed);
        };
        Serial.run(&mut [&mut first, &mut second, &mut third]);
    }));
    assert!(outcome.is_err());
    assert_eq!(ran.load(Ordering::Relaxed), 1);
}

#[test]
fn a_width_is_never_zero() {
    assert_eq!(Shuffled { seed: 0, width: 0 }.width(), 1);
}

/// The use the module is for: bands of one output over shared input, and a
/// wrong split that the shuffled order finds.
#[test]
fn a_shuffled_batch_finds_a_job_that_needs_its_neighbour() {
    fn draw(workers: &dyn Workers, wrong: bool) -> [usize; 16] {
        let input: [usize; 16] = core::array::from_fn(|at| at * 3);
        let mut output = [0; 16];
        let carried = AtomicUsize::new(0);
        let mut jobs: Vec<_> = output
            .chunks_mut(2)
            .zip(input.chunks(2))
            .map(|(band, from)| {
                let carried = &carried;
                move || {
                    for (to, value) in band.iter_mut().zip(from) {
                        let before = carried.fetch_add(*value, Ordering::Relaxed);
                        *to = if wrong { before } else { value + 1 };
                    }
                }
            })
            .collect();
        let mut batch: Vec<&mut Job<'_>> = jobs.iter_mut().map(|job| job as _).collect();
        workers.run(&mut batch);
        drop(batch);
        drop(jobs);
        output
    }
    let shuffled = Shuffled { seed: 1, width: 8 };
    assert_eq!(draw(&Serial, false), draw(&shuffled, false));
    assert_ne!(draw(&Serial, true), draw(&shuffled, true));
}

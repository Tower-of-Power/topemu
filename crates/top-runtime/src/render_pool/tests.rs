// SPDX-License-Identifier: MPL-2.0
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{Condvar, Mutex, atomic::AtomicUsize, mpsc},
    thread::{self, ThreadId},
    time::Duration,
};

use super::*;

mod parity;

fn pool(helpers: usize) -> Pool {
    Pool::new(helpers, || true)
}

/// Jobs that wait for each other. Unlike a `Barrier` it gives up, so a pool that
/// calls too few threads fails the test and does not hang it.
struct Meeting {
    missing: Mutex<usize>,
    complete: Condvar,
}

impl Meeting {
    fn new(jobs: usize) -> Self {
        Self {
            missing: Mutex::new(jobs),
            complete: Condvar::new(),
        }
    }

    /// Whether all came.
    fn wait(&self) -> bool {
        let mut missing = self.missing.lock().unwrap();
        *missing -= 1;
        self.complete.notify_all();
        let (missing, _) = self
            .complete
            .wait_timeout_while(missing, Duration::from_secs(20), |missing| *missing > 0)
            .unwrap();
        *missing == 0
    }
}

/// Runs one batch of `count` jobs that do the same with another number.
fn batch(workers: &dyn Workers, count: usize, job: impl Fn(usize) + Sync) {
    let job = &job;
    let mut jobs: Vec<_> = (0..count).map(|number| move || job(number)).collect();
    let mut jobs: Vec<&mut Job<'_>> = jobs.iter_mut().map(|job| job as _).collect();
    workers.run(&mut jobs);
}

/// How often each job of a batch ran.
fn runs(workers: &dyn Workers, count: usize) -> Vec<usize> {
    let runs: Vec<_> = (0..count).map(|_| AtomicUsize::new(0)).collect();
    batch(workers, count, |number| {
        runs[number].fetch_add(1, Ordering::Relaxed);
    });
    runs.into_iter().map(AtomicUsize::into_inner).collect()
}

#[test]
fn every_job_runs_once() {
    for helpers in [0, 1, 3] {
        let pool = pool(helpers);
        assert_eq!(pool.width(), helpers + 1);
        for count in [0, 1, 2, 16] {
            for _ in 0..50 {
                assert_eq!(runs(&pool, count), vec![1; count]);
            }
        }
        assert_eq!(pool.free.into_inner(), helpers);
    }
}

#[test]
fn two_seats_draw_at_the_same_time() {
    let pool = pool(3);
    let both_draw = Meeting::new(2);
    thread::scope(|scope| {
        for count in [5, 16] {
            let (pool, both_draw) = (&pool, &both_draw);
            scope.spawn(move || {
                batch(pool, count, |number| {
                    assert!(number != 0 || both_draw.wait(), "one seat at a time");
                });
                for _ in 0..200 {
                    assert_eq!(runs(pool, count), vec![1; count]);
                }
            });
        }
    });
    assert_eq!(pool.free.into_inner(), 3);
}

/// Bands of one picture. Every job waits a time of its own from a fixed seed,
/// so the jobs end in many orders.
#[test]
fn late_jobs_give_the_bytes_of_a_run_in_place() {
    fn draw(workers: &dyn Workers, seed: u64) -> Vec<u8> {
        let mut picture = vec![0; 256];
        let mut jobs: Vec<_> = (0_u64..)
            .zip(picture.chunks_mut(16))
            .map(|(band, out)| {
                let wait = (seed + band).wrapping_mul(0xD134_2543_DE82_EF95) >> 56;
                move || {
                    thread::sleep(Duration::from_micros(wait * 4));
                    for (x, pixel) in (0_u64..).zip(out.iter_mut()) {
                        *pixel = ((band * 16 + x) * 7).to_le_bytes()[0];
                    }
                }
            })
            .collect();
        let mut jobs: Vec<&mut Job<'_>> = jobs.iter_mut().map(|job| job as _).collect();
        workers.run(&mut jobs);
        picture
    }
    let pool = pool(3);
    let expected = draw(&Serial, 0);
    for seed in 0..16 {
        assert_eq!(draw(&pool, seed), expected, "seed {seed}");
    }
}

/// P1. Without permits this batch would wait for the other seat: the end of a
/// `rayon` scope waits for helpers that have not started.
#[test]
fn a_batch_ends_while_another_seat_holds_every_worker() {
    let pool = pool(2);
    let open = Mutex::new(false);
    let opened = Condvar::new();
    let (held, holding) = mpsc::channel();
    let (ended, end) = mpsc::channel();
    let outcome = thread::scope(|scope| {
        let (pool, open, opened) = (&pool, &open, &opened);
        scope.spawn(move || {
            batch(pool, 3, |_| {
                held.send(()).unwrap();
                let guard = open.lock().unwrap();
                drop(opened.wait_while(guard, |open| !*open).unwrap());
            });
        });
        // Its caller and both threads of the pool are inside a job now.
        let holds = (0..3).all(|_| holding.recv_timeout(Duration::from_secs(20)).is_ok());
        scope.spawn(move || ended.send(runs(pool, 16)));
        let outcome = end.recv_timeout(Duration::from_secs(20));
        // Opened before anything is asserted, or a failure would never end.
        *open.lock().unwrap() = true;
        opened.notify_all();
        holds.then_some(outcome)
    });
    assert_eq!(outcome, Some(Ok(vec![1; 16])));
}

/// W6. Four threads are each inside a job when one of them fails.
#[test]
fn a_panic_reaches_the_caller_after_the_other_jobs_have_ended() {
    let pool = pool(3);
    for failing in 0..4 {
        let started = Meeting::new(4);
        let ended = AtomicUsize::new(0);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            batch(&pool, 4, |number| {
                assert!(started.wait(), "four threads draw");
                assert_ne!(number, failing, "the job that fails");
                thread::sleep(Duration::from_millis(5));
                ended.fetch_add(1, Ordering::Relaxed);
            });
        }));
        let panic = outcome.unwrap_err();
        let message = panic.downcast_ref::<String>().unwrap();
        assert!(message.contains("the job that fails"), "{message}");
        assert_eq!(ended.into_inner(), 3);
        assert_eq!(pool.free.load(Ordering::Relaxed), 3);
        assert_eq!(runs(&pool, 16), [1; 16], "the pool still works");
    }
}

#[test]
fn the_pool_works_after_every_job_of_a_batch_has_failed() {
    let pool = pool(3);
    let started = Meeting::new(4);
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        batch(&pool, 4, |number| {
            assert!(!started.wait(), "job {number} fails");
        });
    }));
    let panic = outcome.unwrap_err();
    let message = panic.downcast_ref::<String>().unwrap();
    assert!(message.ends_with("fails"), "{message}");
    assert_eq!(pool.free.load(Ordering::Relaxed), 3);
    assert_eq!(runs(&pool, 16), [1; 16]);
}

#[test]
fn a_helper_with_a_wrong_float_mode_takes_no_job() {
    let pool = Pool::new(3, || false);
    let threads: Mutex<Vec<ThreadId>> = Mutex::default();
    batch(&pool, 16, |_| {
        thread::sleep(Duration::from_micros(200));
        threads.lock().unwrap().push(thread::current().id());
    });
    assert_eq!(
        threads.into_inner().unwrap(),
        [thread::current().id(); 16],
        "only the caller draws"
    );
}

#[test]
fn the_process_has_one_pool() {
    assert!(ptr::addr_eq(render_pool(), render_pool()));
    assert!(render_pool().width() >= 1);
    assert_eq!(runs(render_pool(), 16), [1; 16]);
}

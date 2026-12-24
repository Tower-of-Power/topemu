// SPDX-License-Identifier: MPL-2.0
//! Batches of render jobs, and who runs them (ADR-0068 §3.1).
//!
//! A chip that draws divides work it already has into [`Job`]s and gives them
//! to a [`Workers`] as one batch. The core creates no thread: the caller of a
//! run hands the executor in, and [`Serial`] is the default everywhere.
//!
//! 1. **Results never depend on the executor.** The number of jobs may follow
//!    [`Workers::width`]. No byte may: job numbers, job counts and the order in
//!    which jobs end reach no result, counter, saved byte or log.
//! 2. **What a job holds.** Shared references to input that does not change
//!    during the batch, and one exclusive reference to its own output and
//!    scratch. No observer, no sink, no machine and no executor: a job starts no
//!    other job. The types only refuse two jobs with an exclusive reference to
//!    the same place. The rest is a rule for the family, whose test compares
//!    [`Serial`] with [`Shuffled`].
//! 3. **Nothing is allocated here.** The caller owns the jobs and their scratch.
//!
//! [`Shuffled`] is for tests. It runs a batch in another order, without threads,
//! so a job that needs the result of a neighbour gives different bytes on any
//! host.

/// One piece of a batch. It is called once.
pub type Job<'a> = dyn FnMut() + Send + 'a;

/// Runs jobs.
pub trait Workers: Sync {
    /// A hint for how many jobs are worth making, at least 1. Never part of a
    /// result.
    fn width(&self) -> usize;

    /// Runs every job once. All have ended when this returns.
    ///
    /// The order of the slice after the call has no meaning. A panic in a job
    /// goes to the caller after every job that started has ended. Jobs that had
    /// not started may be left out, so the caller merges nothing of that batch.
    fn run(&self, jobs: &mut [&mut Job<'_>]);
}

/// In place and in order.
#[derive(Clone, Copy, Debug, Default)]
pub struct Serial;

impl Workers for Serial {
    fn width(&self) -> usize {
        1
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        for job in jobs {
            job();
        }
    }
}

/// For tests: in place, in an order that the seed and the number of jobs fix.
///
/// The width is free, so one test can compare 1, 2 and 16 jobs in a batch.
#[derive(Clone, Copy, Debug)]
pub struct Shuffled {
    pub seed: u64,
    pub width: usize,
}

impl Workers for Shuffled {
    fn width(&self) -> usize {
        self.width.max(1)
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        // A linear congruential sequence modulo 2^64: the multiplier is 5
        // modulo 8 and the increment is odd. Only the high bits are used.
        let mut state = self.seed;
        for last in (1..jobs.len()).rev() {
            state = state
                .wrapping_mul(0xD134_2543_DE82_EF95)
                .wrapping_add(0x9E37_79B9_7F4A_7C15);
            // 32 bits fit in the `usize` of every target the project builds for.
            let pick = usize::try_from(state >> 32).unwrap_or_default();
            jobs.swap(last, pick % (last + 1));
        }
        Serial.run(jobs);
    }
}

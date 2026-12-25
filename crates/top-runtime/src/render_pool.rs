// SPDX-License-Identifier: MPL-2.0
//! The threads that draw for every machine in the process (ADR-0068 §3.4).
//!
//! Only launch code asks for [`render_pool`], and hands it to the session it
//! builds. Sessions and machines take a `&'static dyn Workers`. The
//! architecture lint pins that.
//!
//! 1. **The caller draws too.** It takes jobs from the same list as the helpers,
//!    so a batch needs no helper to end.
//! 2. **No seat waits for another.** The end of a batch waits for every helper
//!    that was called, also for one that has not started. So a helper is only
//!    called with a permit, and there is one permit for each thread of the pool.
//!    Never more helpers are called than there are threads, so each has a
//!    thread and none stands in line behind the jobs of another seat. A batch
//!    that finds no permit is drawn by its caller alone.
//! 3. **A helper whose floating-point mode is wrong takes no job** (§2.3, F2).
//!    The session checks the thread of the caller.
//! 4. **The join is inside [`Workers::run`]**, so no order or time of a thread
//!    reaches the machine.

use std::{
    slice::IterMut,
    sync::{
        LazyLock, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use rayon::ThreadPool;
use top_core::work::{Job, Serial, Workers};

use crate::thread_priority;

#[cfg(test)]
mod tests;

/// The pool of the process, made at the first call.
///
/// Its width is the number of host threads less one, and at least 1.
#[must_use]
pub fn render_pool() -> &'static dyn Workers {
    static POOL: LazyLock<Pool> = LazyLock::new(|| {
        let threads = thread::available_parallelism().map_or(1, usize::from);
        Pool::new(
            threads.saturating_sub(2),
            top_session::thread_float_mode_holds,
        )
    });
    &*POOL
}

struct Pool {
    /// None if the caller draws everything.
    threads: Option<ThreadPool>,
    width: usize,
    /// Threads of the pool that no batch has called.
    free: AtomicUsize,
    float_mode_holds: fn() -> bool,
}

/// The right to call one thread. It is given back when dropped, also after a
/// panic.
struct Permit<'a>(&'a AtomicUsize);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Release);
    }
}

type Jobs<'list, 'batch, 'job> = Mutex<IterMut<'list, &'batch mut Job<'job>>>;

/// Runs jobs until the list is empty.
fn drain(jobs: &Jobs<'_, '_, '_>) {
    loop {
        // The lock is free again before the job runs.
        let next = jobs.lock().unwrap_or_else(PoisonError::into_inner).next();
        let Some(job) = next else { return };
        job();
    }
}

impl Pool {
    /// A pool with this many threads beside the caller. A host that refuses to
    /// make them gets a pool without any.
    fn new(helpers: usize, float_mode_holds: fn() -> bool) -> Self {
        // 0 would ask rayon for a number of its own.
        let threads = (helpers > 0)
            .then(|| {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(helpers)
                    .thread_name(|number| format!("render-{number}"))
                    .start_handler(|_| thread_priority::interactive())
                    .build()
                    .ok()
            })
            .flatten();
        let helpers = threads.as_ref().map_or(0, |_| helpers);
        Self {
            threads,
            width: helpers + 1,
            free: AtomicUsize::new(helpers),
            float_mode_holds,
        }
    }

    fn permit(&self) -> Option<Permit<'_>> {
        self.free
            .fetch_update(Ordering::Acquire, Ordering::Relaxed, |free| {
                free.checked_sub(1)
            })
            .ok()
            .map(|_| Permit(&self.free))
    }
}

impl Workers for Pool {
    fn width(&self) -> usize {
        self.width
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        let Some(threads) = &self.threads else {
            return Serial.run(jobs);
        };
        let most = jobs.len().saturating_sub(1);
        let jobs = Mutex::new(jobs.iter_mut());
        // A panic in any thread comes out of the scope after all have ended.
        threads.in_place_scope(|scope| {
            for permit in (0..most).map_while(|_| self.permit()) {
                let jobs = &jobs;
                scope.spawn(move |_| {
                    let _permit = permit;
                    if (self.float_mode_holds)() {
                        drain(jobs);
                    }
                });
            }
            drain(&jobs);
        });
    }
}

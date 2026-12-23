// SPDX-License-Identifier: MPL-2.0
//! Host time spent reading disc frames, for the host's own accounting.
//! Nothing here reaches the core.
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

thread_local! {
    static TOTAL: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// Total time this thread has spent inside disc frame reads: cache lookup,
/// waiting for the file, decompression and checks. It only grows.
#[must_use]
pub fn disc_read_time() -> Duration {
    TOTAL.get()
}

pub(super) fn timed<T>(read: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = read();
    TOTAL.set(TOTAL.get() + start.elapsed());
    result
}

// SPDX-License-Identifier: MPL-2.0
use std::{
    thread,
    time::{Duration, Instant},
};

/// Host time on the core thread, measured from an arbitrary monotonic origin.
pub trait Clock {
    fn now(&self) -> Duration;

    /// Wait until the deadline, or return early on a thread unpark. The caller
    /// rechecks commands and the deadline after every return, including spurious ones.
    fn wait_until(&self, deadline: Duration);
}

/// A clock whose type a caller need not know, as `FamilyStart::spawn` takes it.
pub type BoxClock = Box<dyn Clock + Send>;

impl Clock for BoxClock {
    fn now(&self) -> Duration {
        (**self).now()
    }

    fn wait_until(&self, deadline: Duration) {
        (**self).wait_until(deadline);
    }
}

/// The application clock. Tests can drive the same loop with virtual time.
#[derive(Clone)]
pub struct MonotonicClock(Instant);

impl Default for MonotonicClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn wait_until(&self, deadline: Duration) {
        const SPIN_TAIL: Duration = Duration::from_micros(100);
        let remaining = deadline.saturating_sub(self.now());
        if let Some(sleep) = remaining.checked_sub(SPIN_TAIL).filter(|d| !d.is_zero()) {
            thread::park_timeout(sleep);
            return;
        }
        while self.now() < deadline {
            std::hint::spin_loop();
        }
    }
}

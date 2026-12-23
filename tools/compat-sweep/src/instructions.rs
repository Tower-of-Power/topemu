// SPDX-License-Identifier: MPL-2.0

/// Count the emulation thread's user instructions in either runner.
/// Exclude kernel and hypervisor instructions and reject multiplexed counts.
#[derive(Default)]
pub struct Instructions {
    #[cfg(target_os = "linux")]
    counter: Option<perf_event::Counter>,
}

impl Instructions {
    #[cfg(target_os = "linux")]
    pub fn start() -> Self {
        let counter = perf_event::Builder::new()
            .observe_self()
            .build()
            .ok()
            .and_then(|mut counter| {
                counter.enable().ok()?;
                Some(counter)
            });
        Self { counter }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn start() -> Self {
        Self::default()
    }

    #[cfg_attr(not(target_os = "linux"), allow(clippy::unused_self))]
    pub fn pause(&mut self) {
        #[cfg(target_os = "linux")]
        if self
            .counter
            .as_mut()
            .is_some_and(|counter| counter.disable().is_err())
        {
            self.counter = None;
        }
    }

    #[cfg_attr(not(target_os = "linux"), allow(clippy::unused_self))]
    pub fn resume(&mut self) {
        #[cfg(target_os = "linux")]
        if self
            .counter
            .as_mut()
            .is_some_and(|counter| counter.enable().is_err())
        {
            self.counter = None;
        }
    }

    pub fn finish(mut self) -> Option<u64> {
        self.pause();
        #[cfg(target_os = "linux")]
        {
            let count = self.counter?.read_count_and_time().ok()?;
            (count.count > 0 && count.time_running > 0 && count.time_running == count.time_enabled)
                .then_some(count.count)
        }
        #[cfg(not(target_os = "linux"))]
        None
    }
}

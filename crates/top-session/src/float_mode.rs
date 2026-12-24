// SPDX-License-Identifier: MPL-2.0
//! Refusal of a changed floating-point mode (ADR-0068 section 2.3).
//!
//! A family whose renderer uses `top-hostfloat` keeps one [`FloatMode`]. It makes the machine
//! run inside [`FloatMode::run`], before it hands anything to the sinks of the host, asks
//! [`FloatMode::usable`] before it saves, and calls [`FloatMode::restored`] after it replaced the
//! whole machine by a load, a rewind or a power cycle.

use alloc::vec;
use core::fmt;

use top_host_api::{DeviceFault, Diagnostic, SourceId, StopReason, Time};

use crate::system::stopped;

/// The thread does not round to nearest or drops subnormal numbers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WrongFloatMode;

impl fmt::Display for WrongFloatMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "other code in this process changed the floating-point mode, so results would be wrong",
        )
    }
}

impl core::error::Error for WrongFloatMode {}

/// Watches the thread that runs one machine.
#[derive(Debug)]
pub struct FloatMode {
    holds: fn() -> bool,
    /// The machine ran under a wrong mode and was not replaced since.
    damaged: bool,
}

impl FloatMode {
    /// Checks the mode for a session that starts.
    ///
    /// # Errors
    /// The mode is wrong now. The session must not start.
    pub fn new() -> Result<Self, WrongFloatMode> {
        Self::with(top_hostfloat::environment_holds)
    }

    fn with(holds: fn() -> bool) -> Result<Self, WrongFloatMode> {
        let mode = Self {
            holds,
            damaged: false,
        };
        if holds() {
            Ok(mode)
        } else {
            Err(WrongFloatMode)
        }
    }

    /// Runs the machine from `cut`. `run` must not publish anything.
    ///
    /// # Errors
    /// What `run` returns, or a stop that [`StopReason::wrong_float_mode`] recognises. In the
    /// second case the results of `run`, if it ran at all, are not to be used.
    pub fn run<T>(
        &mut self,
        cut: Time,
        run: impl FnOnce() -> Result<T, StopReason>,
    ) -> Result<T, StopReason> {
        if self.damaged || !(self.holds)() {
            return Err(refusal(cut));
        }
        let result = run();
        if (self.holds)() {
            return result;
        }
        self.damaged = true;
        Err(refusal(cut))
    }

    /// False while the machine holds results of a run under a wrong mode. It must not be saved.
    #[must_use]
    pub const fn usable(&self) -> bool {
        !self.damaged
    }

    /// The whole machine was replaced.
    pub const fn restored(&mut self) {
        self.damaged = false;
    }
}

/// `cut` is the last one with right results.
fn refusal(cut: Time) -> StopReason {
    StopReason {
        device_errors: vec![DeviceFault {
            source: SourceId(0),
            code: 0,
            diagnostics: vec![Diagnostic::FloatMode],
        }],
        ..stopped(cut, cut)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::cell::Cell;
    use std::thread_local;

    use super::*;

    thread_local! {
        /// Checks that still succeed.
        static GOOD: Cell<u32> = const { Cell::new(0) };
    }

    fn scripted() -> bool {
        GOOD.with(|good| {
            let left = good.get();
            good.set(left.saturating_sub(1));
            left > 0
        })
    }

    fn after(good: u32) -> FloatMode {
        GOOD.set(good + 1);
        FloatMode::with(scripted).unwrap()
    }

    const CUT: Time = Time::md(7);

    #[test]
    fn a_session_does_not_start_under_a_wrong_mode() {
        GOOD.set(0);
        assert_eq!(FloatMode::with(scripted).unwrap_err(), WrongFloatMode);
        assert!(FloatMode::new().is_ok());
    }

    #[test]
    fn a_wrong_mode_at_entry_does_not_run_the_machine() {
        let mut mode = after(0);
        let stop = mode
            .run(CUT, || -> Result<(), _> { panic!("the machine ran") })
            .unwrap_err();
        assert!(stop.wrong_float_mode());
        assert_eq!(stop.cut, CUT);
        // The machine is as it was, so the next run may go on.
        assert!(mode.usable());
        GOOD.set(2);
        assert_eq!(mode.run(CUT, || Ok(5)), Ok(5));
    }

    #[test]
    fn a_wrong_mode_at_exit_withholds_the_result_until_the_machine_is_replaced() {
        let mut mode = after(1);
        let stop = mode.run(CUT, || Ok(5)).unwrap_err();
        assert!(stop.wrong_float_mode());
        assert!(!mode.usable());
        // The mode is right again, but the machine is not.
        GOOD.set(9);
        assert!(mode.run(CUT, || Ok(5)).unwrap_err().wrong_float_mode());
        mode.restored();
        assert!(mode.usable());
        assert_eq!(mode.run(CUT, || Ok(5)), Ok(5));
    }

    #[test]
    fn an_ordinary_stop_passes() {
        let mut mode = after(2);
        let stop = mode.run(CUT, || Err::<(), _>(stopped(CUT, CUT)));
        assert_eq!(stop, Err(stopped(CUT, CUT)));
        assert!(!stop.unwrap_err().wrong_float_mode());
    }
}

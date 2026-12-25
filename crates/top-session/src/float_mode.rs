// SPDX-License-Identifier: MPL-2.0
//! Refusal of a changed floating-point mode (ADR-0068 section 2.3).
//!
//! A family whose renderer uses `top-hostfloat` keeps one [`FloatMode`]. It makes the machine
//! run inside [`FloatMode::run`], before it hands anything to the sinks of the host, asks
//! [`FloatMode::usable`] before it saves, also before it keeps a copy to undo a load, and calls
//! [`FloatMode::restored`] after it replaced the whole machine by a load, a rewind or a power
//! cycle.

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

/// Whether this thread has the floating-point mode that render jobs need. For a
/// thread that takes jobs of a run; [`FloatMode`] watches the thread of the run.
#[must_use]
pub fn thread_float_mode_holds() -> bool {
    top_hostfloat::environment_holds()
}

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
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

    use super::*;

    type Script = (&'static AtomicU32, fn() -> bool);

    /// A check of its own for each test, and how many times it still succeeds.
    macro_rules! script {
        () => {{
            static GOOD: AtomicU32 = AtomicU32::new(0);
            fn holds() -> bool {
                let next = |left: u32| left.checked_sub(1);
                GOOD.fetch_update(Relaxed, Relaxed, next).is_ok()
            }
            (&GOOD, holds as fn() -> bool)
        }};
    }

    /// A session that started, and whose next `good` checks succeed.
    fn after((left, holds): Script, good: u32) -> FloatMode {
        left.store(good + 1, Relaxed);
        FloatMode::with(holds).unwrap()
    }

    const CUT: Time = Time::md(7);

    #[test]
    fn a_session_does_not_start_under_a_wrong_mode() {
        let (_, holds) = script!();
        assert_eq!(FloatMode::with(holds).unwrap_err(), WrongFloatMode);
        assert!(FloatMode::new().is_ok());
    }

    #[test]
    fn a_wrong_mode_at_entry_does_not_run_the_machine() {
        let script = script!();
        let mut mode = after(script, 0);
        let stop = mode
            .run(CUT, || -> Result<(), _> { panic!("the machine ran") })
            .unwrap_err();
        assert!(stop.wrong_float_mode());
        assert_eq!(stop.cut, CUT);
        // The machine is as it was, so the next run may go on.
        assert!(mode.usable());
        script.0.store(2, Relaxed);
        assert_eq!(mode.run(CUT, || Ok(5)), Ok(5));
    }

    #[test]
    fn a_wrong_mode_at_exit_withholds_the_result_until_the_machine_is_replaced() {
        let script = script!();
        let mut mode = after(script, 1);
        let stop = mode.run(CUT, || Ok(5)).unwrap_err();
        assert!(stop.wrong_float_mode());
        assert!(!mode.usable());
        // The mode is right again, but the machine is not.
        script.0.store(9, Relaxed);
        assert!(mode.run(CUT, || Ok(5)).unwrap_err().wrong_float_mode());
        mode.restored();
        assert!(mode.usable());
        assert_eq!(mode.run(CUT, || Ok(5)), Ok(5));
    }

    #[test]
    fn an_ordinary_stop_passes() {
        let mut mode = after(script!(), 2);
        let stop = mode.run(CUT, || Err::<(), _>(stopped(CUT, CUT)));
        assert_eq!(stop, Err(stopped(CUT, CUT)));
        assert!(!stop.unwrap_err().wrong_float_mode());
    }
}

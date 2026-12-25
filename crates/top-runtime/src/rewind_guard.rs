// SPDX-License-Identifier: MPL-2.0
//! The guards of the rewind history (ADR-0071 §5.2 and §5.3): what a player is
//! told about it, and when it gives way to the speed of the game.
use std::time::Duration;

/// Whether the running game keeps a rewind history, and why not.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RewindState {
    /// Switched off, or locked by integrity mode.
    #[default]
    Off,
    /// The session cannot rewind.
    Unavailable,
    /// The player has not chosen, and the console starts without it.
    OffByDefault,
    On,
    /// The history has no room for one second of this game.
    StoppedForMemory,
    /// The captures took too much of the time of a field.
    StoppedForTime,
}

impl RewindState {
    /// It stays stopped until the player changes a rewind setting.
    pub(crate) const fn stopped(self) -> bool {
        matches!(self, Self::StoppedForMemory | Self::StoppedForTime)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Verdict {
    Keep,
    /// Capture fewer fields from now on.
    Space,
    Stop,
}

/// Spaces the captures when they are slow, and then stops them. A window is
/// slow when its 99th percentile is above a tenth of a field. One slow window
/// can be the host, so it takes two in a row.
#[derive(Debug)]
pub(crate) struct CaptureGuard {
    /// One capture for so many fields: 1, 2 or 4.
    every: u32,
    /// Fields since the last capture.
    passed: u32,
    captures: u32,
    slow: u32,
    slow_windows: u32,
}

impl Default for CaptureGuard {
    fn default() -> Self {
        Self {
            every: 1,
            passed: 0,
            captures: 0,
            slow: 0,
            slow_windows: 0,
        }
    }
}

impl CaptureGuard {
    /// A guard that already captures one field for so many.
    pub(crate) fn spaced(every: u32) -> Self {
        Self {
            every,
            ..Self::default()
        }
    }

    const WINDOW: u32 = 120;
    /// Two of 120 put the 99th percentile above the limit.
    const SLOW: u32 = 2;

    pub(crate) const fn every(&self) -> u32 {
        self.every
    }

    /// One more slow capture ends the second slow window in a row.
    #[cfg(test)]
    pub(crate) fn nearly_slow(&mut self) {
        self.captures = Self::WINDOW - 1;
        self.slow = self.captures;
        self.slow_windows = 1;
    }

    /// A field has ended. Returns whether to capture its cut.
    pub(crate) fn field(&mut self) -> bool {
        self.passed += 1;
        self.due()
    }

    /// Whether a capture is due, without another field.
    pub(crate) const fn due(&self) -> bool {
        self.passed >= self.every
    }

    /// A capture took `spent`, in a game whose field lasts `field`.
    pub(crate) fn captured(&mut self, spent: Duration, field: Duration) -> Verdict {
        self.passed = 0;
        self.captures += 1;
        self.slow += u32::from(spent > field / 10);
        if self.captures < Self::WINDOW {
            return Verdict::Keep;
        }
        let slow = self.slow >= Self::SLOW;
        self.captures = 0;
        self.slow = 0;
        self.slow_windows = if slow { self.slow_windows + 1 } else { 0 };
        if self.slow_windows < 2 {
            return Verdict::Keep;
        }
        self.slow_windows = 0;
        if self.every == 4 {
            return Verdict::Stop;
        }
        self.every *= 2;
        Verdict::Space
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELD: Duration = Duration::from_millis(16);
    const SLOW: Duration = Duration::from_millis(2);
    const FAST: Duration = Duration::from_millis(1);

    /// The verdicts of one window with so many slow captures.
    fn window(guard: &mut CaptureGuard, slow: u32) -> Verdict {
        let mut last = Verdict::Keep;
        for capture in 0..CaptureGuard::WINDOW {
            assert_eq!(last, Verdict::Keep);
            let spent = if capture < slow { SLOW } else { FAST };
            last = guard.captured(spent, FIELD);
        }
        last
    }

    #[test]
    fn slow_captures_are_spaced_twice_and_then_stop() {
        let mut guard = CaptureGuard::default();
        for (every, verdict) in [(2, Verdict::Space), (4, Verdict::Space), (4, Verdict::Stop)] {
            assert_eq!(window(&mut guard, 2), Verdict::Keep);
            assert_eq!(window(&mut guard, 2), verdict);
            assert_eq!(guard.every(), every);
        }
    }

    #[test]
    fn a_single_slow_window_changes_nothing() {
        let mut guard = CaptureGuard::default();
        for slow in [120, 1, 2, 0, 60, 1] {
            assert_eq!(window(&mut guard, slow), Verdict::Keep);
        }
        assert_eq!(guard.every(), 1);
    }

    #[test]
    fn spacing_counts_fields_from_the_last_capture() {
        let mut guard = CaptureGuard {
            every: 4,
            ..CaptureGuard::default()
        };
        for _ in 0..3 {
            let due: Vec<_> = (0..4).map(|_| guard.field()).collect();
            assert_eq!(due, [false, false, false, true]);
            guard.captured(FAST, FIELD);
        }
    }
}

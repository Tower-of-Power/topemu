// SPDX-License-Identifier: MPL-2.0
//! The motors of the host controllers (ADR-0065 §8).
use std::time::{Duration, Instant};

use top_platform_sdl::SdlPlatform;
use top_runtime::input::{HostRumble, InputProvider};

/// How long a controller holds a level without another word from us.
const HOLD: Duration = Duration::from_millis(500);
/// How often a level that stays is said again.
const REFRESH: Duration = Duration::from_millis(200);
/// How long the test of a strength lasts.
const TEST: Duration = Duration::from_millis(500);

/// What the host controllers were last told.
#[derive(Default)]
pub(super) struct Motors {
    told: HostRumble,
    due: Option<Instant>,
    /// The player feels the strength of a setting: a controller, its level and
    /// the end.
    test: Option<(u8, [u16; 2], Instant)>,
}

impl Motors {
    /// Let a controller vibrate for a moment.
    pub(super) fn test(&mut self, slot: u8, level: [u16; 2]) {
        self.test = Some((slot, level, Instant::now() + TEST));
    }

    /// The controller and the level of the last test.
    #[cfg(test)]
    pub(super) fn testing(&self) -> Option<(u8, [u16; 2])> {
        self.test.map(|(slot, level, _)| (slot, level))
    }

    /// The levels of the machine, under a test that has not ended.
    fn tested(&mut self, mut wanted: HostRumble, now: Instant) -> HostRumble {
        self.test = self.test.filter(|&(.., end)| now < end);
        if let Some((slot, level, _)) = self.test
            && let Some(motors) = wanted.0.get_mut(usize::from(slot))
        {
            *motors = level;
        }
        wanted
    }

    /// Tell the controllers whose level is new, and all that vibrate when the
    /// last word gets old.
    fn follow(&mut self, wanted: HostRumble, now: Instant, mut tell: impl FnMut(u8, [u16; 2])) {
        let refresh = self.due.is_none_or(|due| now >= due);
        for (slot, (told, wanted)) in (0..).zip(self.told.0.iter().zip(wanted.0)) {
            if *told != wanted || (refresh && wanted != [0; 2]) {
                tell(slot, wanted);
            }
        }
        // A controller with a new level can hear it again early, never late.
        if refresh {
            self.due = Some(now + REFRESH);
        }
        self.told = wanted;
    }
}

impl<I: InputProvider + Clone + 'static> super::Desktop<I> {
    /// Drive the controller of every player as the machine drives its motors.
    /// All are silent while the game is paused, without focus, or when the
    /// interface has the input.
    pub(super) fn sync_rumble(
        &mut self,
        platform: &mut SdlPlatform<impl top_platform_sdl::AccessibilityAdapter>,
        focused: bool,
    ) {
        let active = focused && !self.ui_owns_input();
        let wanted = self
            .game
            .as_ref()
            .filter(|game| active && !game.paused())
            .map(|game| game.core.runtime.status().rumble)
            .unwrap_or_default();
        let now = Instant::now();
        let wanted = if focused {
            self.motors.tested(wanted, now)
        } else {
            wanted
        };
        self.motors.follow(wanted, now, |slot, [strong, weak]| {
            let hold = if [strong, weak] == [0; 2] {
                Duration::ZERO
            } else {
                HOLD
            };
            let hold = u32::try_from(hold.as_millis()).unwrap_or(u32::MAX);
            platform.set_rumble(slot, strong, weak, hold);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_controller_follows_its_own_level() {
        let start = Instant::now();
        let mut motors = Motors::default();
        let mut said = |rumble: &[(usize, [u16; 2])], ms| {
            let mut wanted = HostRumble::default();
            for &(slot, level) in rumble {
                wanted.0[slot] = level;
            }
            let mut said = Vec::new();
            let now = start + Duration::from_millis(ms);
            motors.follow(wanted, now, |slot, level| said.push((slot, level)));
            said
        };
        assert_eq!(said(&[], 0), []);
        let both = [(0, [9, 0]), (1, [0, 7])];
        assert_eq!(said(&both, 10), [(0, [9, 0]), (1, [0, 7])]);
        // The same level is not said again until it gets old.
        assert_eq!(said(&both, 20), []);
        assert_eq!(said(&both, 200), [(0, [9, 0]), (1, [0, 7])]);
        // One stops, and the other goes on.
        assert_eq!(said(&both[1..], 210), [(0, [0, 0])]);
        assert_eq!(said(&both[1..], 400), [(1, [0, 7])]);
        assert_eq!(said(&[], 410), [(1, [0, 0])]);
        assert_eq!(said(&[], 1000), []);
    }

    #[test]
    fn a_test_is_felt_for_a_moment() {
        let mut motors = Motors::default();
        motors.test(2, [0, 9]);
        let now = Instant::now();
        let mut playing = HostRumble::default();
        playing.0[0] = [5, 5];
        let mut both = playing;
        both.0[2] = [0, 9];
        assert_eq!(motors.tested(playing, now), both);
        assert_eq!(motors.tested(playing, now + TEST), playing);
        assert_eq!(
            motors.tested(playing, now),
            playing,
            "it does not come back"
        );
    }
}

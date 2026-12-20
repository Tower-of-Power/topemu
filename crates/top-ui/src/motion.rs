// SPDX-License-Identifier: MPL-2.0
//! Motion preference shared by the desktop library and the living room
//! (plan r3 §5.2, UX-C0 #1044).
//!
//! The host owns the preference: it stores [`MotionPreference`], asks the
//! operating system whether reduced motion is on, and hands the resolved
//! [`Motion`] to every screen. Screens never query the OS themselves.
//!
//! Rules every consumer follows:
//!
//! 1. With reduced motion, every transition is instant: scale its duration
//!    with [`Motion::duration`] or its progress with [`Motion::progress`],
//!    which both collapse to the end state.
//! 2. No continuous animation on an idle screen, whatever the preference:
//!    a screen that is not changing requests no repaint. Animations run
//!    only in response to a change (focus, selection, a picture arriving)
//!    and stop when they reach their end state.
//! 3. The preference never affects emulation; it is presentation only.

/// What the player chose in settings. `FollowOs` is the default, so a
/// config without the key keeps the platform's behaviour.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum MotionPreference {
    #[default]
    FollowOs,
    Full,
    Reduced,
}

impl MotionPreference {
    pub const ALL: [Self; 3] = [Self::FollowOs, Self::Full, Self::Reduced];

    /// The stable config value.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::FollowOs => "os",
            Self::Full => "full",
            Self::Reduced => "reduced",
        }
    }

    /// Reads a config value. Unknown values from a newer shell read as `None`
    /// so the caller can fall back to the default without rewriting them.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preference| preference.key() == key)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FollowOs => "Follow system",
            Self::Full => "Full motion",
            Self::Reduced => "Reduced motion",
        }
    }

    /// Combines the preference with what the host read from the OS. An
    /// unknown OS setting (`None`, as in headless tests) counts as full motion.
    #[must_use]
    pub fn resolve(self, os_reduced: Option<bool>) -> Motion {
        let reduced = match self {
            Self::FollowOs => os_reduced.unwrap_or(false),
            Self::Full => false,
            Self::Reduced => true,
        };
        Motion { reduced }
    }
}

/// The resolved preference, as screens consume it.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Motion {
    pub reduced: bool,
}

impl Motion {
    pub const FULL: Self = Self { reduced: false };
    pub const REDUCED: Self = Self { reduced: true };

    /// The factor to multiply an animation's duration by: 0 when reduced.
    #[must_use]
    pub const fn factor(self) -> f32 {
        if self.reduced { 0. } else { 1. }
    }

    /// A transition's duration in seconds; zero (instant) when reduced.
    #[must_use]
    pub fn duration(self, seconds: f64) -> f64 {
        if self.reduced || !seconds.is_finite() {
            0.
        } else {
            seconds.max(0.)
        }
    }

    /// Progress in `0..=1` of a transition that started `elapsed` seconds
    /// ago and lasts `seconds`. Reduced motion, a zero duration or a
    /// non-finite input jump straight to the end state.
    #[must_use]
    pub fn progress(self, elapsed: f64, seconds: f64) -> f64 {
        let duration = self.duration(seconds);
        if duration <= 0. || !elapsed.is_finite() {
            return 1.;
        }
        (elapsed / duration).clamp(0., 1.)
    }

    /// Whether a transition at `progress` still needs another frame. Use it
    /// to decide on `request_repaint`: a finished or instant transition
    /// never keeps an idle screen repainting.
    #[must_use]
    pub fn animating(self, progress: f64) -> bool {
        !self.reduced && progress < 1.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_os_takes_the_platform_value_and_defaults_to_full_motion() {
        assert_eq!(MotionPreference::default(), MotionPreference::FollowOs);
        assert!(MotionPreference::FollowOs.resolve(Some(true)).reduced);
        assert!(!MotionPreference::FollowOs.resolve(Some(false)).reduced);
        assert!(!MotionPreference::FollowOs.resolve(None).reduced);
    }

    #[test]
    fn explicit_preferences_override_the_platform() {
        for os in [None, Some(false), Some(true)] {
            assert_eq!(MotionPreference::Full.resolve(os), Motion::FULL);
            assert_eq!(MotionPreference::Reduced.resolve(os), Motion::REDUCED);
        }
    }

    #[test]
    fn reduced_motion_makes_every_transition_instant() {
        let reduced = Motion::REDUCED;
        assert!(reduced.factor().abs() < f32::EPSILON);
        assert!(reduced.duration(0.25).abs() < f64::EPSILON);
        assert!((reduced.progress(0., 0.25) - 1.).abs() < f64::EPSILON);
        assert!(!reduced.animating(0.));

        let full = Motion::FULL;
        assert!((full.factor() - 1.).abs() < f32::EPSILON);
        assert!((full.duration(0.25) - 0.25).abs() < f64::EPSILON);
        assert!((full.progress(0.125, 0.25) - 0.5).abs() < 1e-9);
        assert!(full.animating(0.5));
        assert!(!full.animating(1.));
        assert!((full.progress(1., 0.25) - 1.).abs() < f64::EPSILON);
        assert!((full.progress(0., 0.) - 1.).abs() < f64::EPSILON);
        assert!((full.progress(f64::NAN, 0.25) - 1.).abs() < f64::EPSILON);
        assert!(full.duration(-1.).abs() < f64::EPSILON);
    }

    #[test]
    fn preference_keys_round_trip() {
        for preference in MotionPreference::ALL {
            assert_eq!(
                MotionPreference::from_key(preference.key()),
                Some(preference)
            );
        }
        assert_eq!(MotionPreference::from_key("sideways"), None);
    }
}

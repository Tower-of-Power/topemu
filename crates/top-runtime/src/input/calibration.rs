// SPDX-License-Identifier: MPL-2.0
//! The dead zone and the recorded travel of a host stick.

/// The controllers that have sticks and triggers here.
pub(super) const PADS: usize = 4;

/// Host sticks as `[left x, left y, right x, right y]` per controller slot,
/// positive to the right and down.
pub type Sticks = [[i16; 4]; PADS];

/// Host triggers as `[left, right]` per controller slot, from 0 at rest to
/// `i16::MAX`.
pub type Triggers = [[i16; 2]; PADS];

/// The dead zone used until the player changes it, in percent of travel.
pub const STICK_DEAD_ZONE: u8 = 15;

/// The travel recorded for one host stick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StickCalibration {
    pub centre: [i16; 2],
    pub min: [i16; 2],
    pub max: [i16; 2],
}

impl Default for StickCalibration {
    fn default() -> Self {
        Self {
            centre: [0; 2],
            min: [i16::MIN; 2],
            max: [i16::MAX; 2],
        }
    }
}

impl StickCalibration {
    /// The least travel either side of the centre that is a usable record.
    pub const MIN_TRAVEL: i16 = 8_000;

    /// Whether each axis travelled far enough both ways.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        (0..2).all(|axis| {
            self.min[axis].saturating_add(Self::MIN_TRAVEL) <= self.centre[axis]
                && self.centre[axis].saturating_add(Self::MIN_TRAVEL) <= self.max[axis]
        })
    }

    /// `centre x, centre y, min x, min y, max x, max y`.
    #[must_use]
    pub fn to_setting(self) -> String {
        let [cx, cy] = self.centre;
        let [lx, ly] = self.min;
        let [hx, hy] = self.max;
        format!("{cx},{cy},{lx},{ly},{hx},{hy}")
    }

    /// `None` for text that is not six numbers or not a usable record.
    #[must_use]
    pub fn from_setting(text: &str) -> Option<Self> {
        let mut values = text.split(',').map(|value| value.trim().parse::<i16>());
        let mut next = || values.next()?.ok();
        let calibration = Self {
            centre: [next()?, next()?],
            min: [next()?, next()?],
            max: [next()?, next()?],
        };
        (values.next().is_none() && calibration.is_usable()).then_some(calibration)
    }

    fn axis(&self, raw: i16, axis: usize) -> f32 {
        let centre = f32::from(self.centre[axis]);
        let offset = f32::from(raw) - centre;
        let travel = if offset >= 0.0 {
            f32::from(self.max[axis]) - centre
        } else {
            centre - f32::from(self.min[axis])
        };
        (offset / travel.max(1.0)).clamp(-1.0, 1.0)
    }

    /// A stick as `-1.0..=1.0` per axis, with a round dead zone around the
    /// centre and the rest of the travel stretched over the full range.
    #[must_use]
    pub fn shape(&self, raw: [i16; 2], dead_zone: u8) -> [f32; 2] {
        let [x, y] = [self.axis(raw[0], 0), self.axis(raw[1], 1)];
        let reach = x.hypot(y);
        let dead = f32::from(dead_zone.min(90)) / 100.0;
        if reach <= dead {
            return [0.0; 2];
        }
        let scale = (reach - dead) / (1.0 - dead) / reach;
        [(x * scale).clamp(-1.0, 1.0), (y * scale).clamp(-1.0, 1.0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::float_cmp)] // The ends and the centre are exact values.
    fn calibration_round_trips_and_rejects_a_short_travel() {
        let calibration = StickCalibration {
            centre: [100, -200],
            min: [-30_000, -31_000],
            max: [29_000, 32_000],
        };
        assert_eq!(
            StickCalibration::from_setting(&calibration.to_setting()),
            Some(calibration)
        );
        assert_eq!(
            StickCalibration::from_setting("0,0,-100,-100,100,100"),
            None
        );
        assert_eq!(StickCalibration::from_setting("junk"), None);
        assert_eq!(calibration.shape([29_000, -200], 0), [1.0, 0.0]);
    }
}

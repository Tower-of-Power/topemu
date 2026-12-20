// SPDX-License-Identifier: MPL-2.0
//! Normalize host motion into Game Boy accelerometer events.

use top_host_api::{HostEvent, HostEventKind};

const UNITS_PER_G: i64 = 8192;

/// A normalized acceleration sample. Positive axes point left and up.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbTilt {
    pub x: i16,
    pub y: i16,
}

impl GbTilt {
    /// Map a relative mouse sample at 64 pixels per g. Positive input
    /// deltas point right and down.
    #[must_use]
    pub fn from_mouse_delta(dx: i32, dy: i32) -> Self {
        Self {
            x: axis(-i64::from(dx) * (UNITS_PER_G / 64)),
            y: axis(-i64::from(dy) * (UNITS_PER_G / 64)),
        }
    }

    /// Map a signed stick sample with one g at full deflection. Positive
    /// input axes point right and up.
    #[must_use]
    pub fn from_stick(right: i16, up: i16) -> Self {
        Self {
            x: axis(divide_rounded(-i64::from(right), 4)),
            y: axis(divide_rounded(i64::from(up), 4)),
        }
    }

    /// Map a motion sensor's gravity or linear acceleration estimate in
    /// milli-g. Positive input axes point left and up.
    #[must_use]
    pub fn from_gyro_sample(left_mg: i32, up_mg: i32) -> Self {
        let normalize = |mg| axis(divide_rounded(i64::from(mg) * UNITS_PER_G, 1000));
        Self {
            x: normalize(left_mg),
            y: normalize(up_mg),
        }
    }

    /// Submit at the receiving session's current cut.
    #[must_use]
    pub const fn event(self, seat: u8) -> HostEvent {
        HostEvent {
            at: None,
            kind: HostEventKind::GbTilt {
                seat,
                x: self.x,
                y: self.y,
            },
        }
    }
}

fn divide_rounded(value: i64, divisor: i64) -> i64 {
    (value + value.signum() * (divisor / 2)) / divisor
}

fn axis(units: i64) -> i16 {
    i16::try_from(units).unwrap_or(if units < 0 { i16::MIN } else { i16::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_sources_agree_on_units_and_clamp_at_four_g() {
        let left_down = GbTilt { x: 8192, y: -8192 };
        assert_eq!(GbTilt::from_mouse_delta(-64, 64), left_down);
        assert_eq!(GbTilt::from_stick(i16::MIN, i16::MIN), left_down);
        assert_eq!(GbTilt::from_gyro_sample(1000, -1000), left_down);
        assert_eq!(
            GbTilt::from_mouse_delta(i32::MIN, i32::MAX),
            GbTilt {
                x: i16::MAX,
                y: i16::MIN
            }
        );
        assert_eq!(
            GbTilt::from_gyro_sample(4000, -4001).event(1).kind,
            HostEventKind::GbTilt {
                seat: 1,
                x: i16::MAX,
                y: i16::MIN
            }
        );
    }
}

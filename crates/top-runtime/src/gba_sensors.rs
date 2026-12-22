// SPDX-License-Identifier: MPL-2.0
//! Normalize host motion into Game Boy Advance cartridge sensor samples.
//!
//! The sample is a session input: movies and netplay record the codes, never
//! the host device they came from. The codes follow the measured ranges in
//! `top_core::gba::cart::sensors`. Which way each axis grows on the original
//! slot is host orientation (U-2662).

pub use top_core::gba::cart::Sensors as GbaSensors;
use top_host_api::{HostEvent, HostEventKind, Time};

/// Neutral codes and half ranges of the 12-bit converters.
const TILT_X: (f32, f32) = (914.0, 228.0); // 392h, 2AFh..477h
const TILT_Y: (f32, f32) = (928.0, 222.0); // 3A0h, 2C3h..480h
const GYRO_Z: (f32, f32) = (1728.0, 800.0); // 6C0h, clockwise above

/// A stick travel below this counts as released.
const STICK_DEADZONE: f32 = 0.15;
/// Standard gravity in m/s², one full tilt unit.
const GRAVITY: f32 = 9.806_65;
/// Yaw rate that reaches the full gyro range, in rad/s.
const FULL_RATE: f32 = 6.0;

/// What the host devices report now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HostMotion {
    /// Right stick, +X right and +Y down, in `-1..=1`.
    pub stick: [f32; 2],
    /// Pointer offset from the window centre while its button is held,
    /// +X right and +Y down, in `-1..=1`.
    pub pointer: Option<[f32; 2]>,
    /// Controller accelerometer in m/s², SDL gamepad axes.
    pub accel: Option<[f32; 3]>,
    /// Controller gyroscope in rad/s, SDL gamepad axes.
    pub gyro: Option<[f32; 3]>,
}

/// One normalized sample for the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaSensorSample {
    pub solar: u8,
    pub gyro_z: u16,
    pub tilt_x: u16,
    pub tilt_y: u16,
}

impl GbaSensorSample {
    /// The host event at `at`.
    #[must_use]
    pub const fn event(self, at: Time) -> HostEvent {
        HostEvent {
            at: Some(at),
            kind: HostEventKind::GbaSensors {
                seat: 0,
                solar: self.solar,
                gyro_z: self.gyro_z,
                tilt_x: self.tilt_x,
                tilt_y: self.tilt_y,
            },
        }
    }
}

/// Host settings of the sensors of one running cartridge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaSensorHost {
    pub sensors: GbaSensors,
    /// Light on the solar sensor, 0 dark to 255 bright.
    pub solar: u8,
}

impl GbaSensorHost {
    #[must_use]
    pub const fn new(sensors: GbaSensors) -> Self {
        Self { sensors, solar: 0 }
    }

    /// The pointer wins over a deflected stick, which wins over the motion
    /// sensors. With none of them the handheld is level and still.
    #[must_use]
    pub fn sample(&self, motion: HostMotion) -> GbaSensorSample {
        let stick = motion
            .stick
            .map(|v| if v.abs() < STICK_DEADZONE { 0.0 } else { v });
        let manual = motion
            .pointer
            .or_else(|| stick.iter().any(|&v| v != 0.0).then_some(stick));
        let [x, y] = manual.unwrap_or_else(|| {
            motion
                .accel
                .map_or([0.0; 2], |[ax, _, az]| [-ax / GRAVITY, az / GRAVITY])
        });
        let turn = manual.map_or_else(
            || motion.gyro.map_or(0.0, |[_, yaw, _]| -yaw / FULL_RATE),
            |[x, _]| x,
        );
        GbaSensorSample {
            solar: self.solar,
            gyro_z: code(GYRO_Z, turn),
            tilt_x: code(TILT_X, x),
            tilt_y: code(TILT_Y, y),
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the clamped range fits the 12-bit converters"
)]
fn code((centre, half): (f32, f32), value: f32) -> u16 {
    // NaN from a faulty device reads as level.
    let value = if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (centre + value * half).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(motion: HostMotion) -> (u16, u16, u16) {
        let sample = GbaSensorHost::default().sample(motion);
        (sample.gyro_z, sample.tilt_x, sample.tilt_y)
    }

    #[test]
    fn rest_is_the_neutral_sample_and_full_travel_reaches_the_ends() {
        assert_eq!(codes(HostMotion::default()), (0x6c0, 0x392, 0x3a0));
        let full = HostMotion {
            stick: [1.0, 1.0],
            ..HostMotion::default()
        };
        assert_eq!(codes(full), (0x9e0, 0x476, 0x47e));
        let back = HostMotion {
            stick: [-1.0, -1.0],
            ..HostMotion::default()
        };
        assert_eq!(codes(back), (0x3a0, 0x2ae, 0x2c2));
    }

    #[test]
    fn pointer_then_stick_then_motion_sensors() {
        let sensors = HostMotion {
            stick: [0.1, -0.1],
            accel: Some([-GRAVITY, 0.0, GRAVITY]),
            gyro: Some([0.0, -FULL_RATE, 0.0]),
            pointer: None,
        };
        // The stick rests inside its dead zone, so the sensors count.
        assert_eq!(codes(sensors), (0x9e0, 0x476, 0x47e));
        let held = HostMotion {
            pointer: Some([0.0, 0.0]),
            ..sensors
        };
        assert_eq!(codes(held), (0x6c0, 0x392, 0x3a0));
    }
}

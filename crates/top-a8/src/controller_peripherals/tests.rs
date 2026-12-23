// SPDX-License-Identifier: MPL-2.0

use crate::controller::ControllerDevice;

use super::{
    trackball::Trackball,
    xg1::{SensorClock, Xg1, Xg1Levels, Xg1Sensor},
};

const STEP: i32 = 1 << 16;

// Single-source (Altirra) timing vectors from the controller specification.
#[test]
fn trackball_deadlines_reversal_and_restore() {
    let mut ball = Trackball::new(0);
    ball.queue_motion(0, 2 * STEP, -2 * STEP);
    ball.advance_to(31);
    assert_eq!(ControllerDevice::Trackball(ball).direction_levels(), 0xF);
    ball.advance_to(32);
    assert_eq!(ball.direction_levels(), 1);
    ball.advance_to(35);
    let mut restored = Trackball::from_state(ball.state());

    for (tick, levels) in [(39, 0xB), (46, 0xB), (53, 4), (60, 4)] {
        for unit in [&mut ball, &mut restored] {
            if tick == 53 {
                unit.queue_motion(50, -STEP, STEP);
            }
            unit.advance_to(tick);
            assert_eq!(unit.direction_levels(), levels);
        }
        assert_eq!(restored.state(), ball.state());
    }
    for (left, right) in [(false, true), (true, false), (true, true), (false, false)] {
        ball.set_fire(left, right);
        assert_eq!(
            ControllerDevice::Trackball(ball).trigger_level(),
            !(left || right)
        );
    }
}

/// Feed one full line with a single lit hires pixel, or none.
fn line(sensor: &mut Xg1Sensor, aim: [u8; 2], scanline: u16, lit: Option<usize>) {
    for x in 0..228_u8 {
        let luma = [0, 1].map(|half| u8::from(lit == Some(2 * usize::from(x) + half)) * 15);
        let at = SensorClock {
            line_start: u64::from(scanline) * 228,
            scanline,
            x,
        };
        sensor.observe(aim, at, luma, 0);
    }
}

#[test]
fn xg1_sensor_is_independent_and_restores_mid_pulse() {
    let aim = [128, 128];
    let mut gun = Xg1 {
        levels: Xg1Levels::new(Some(aim), false).unwrap(),
        sensor: Xg1Sensor::IDLE,
    };
    let row = 131 * 228;
    for scanline in 130..=132 {
        line(&mut gun.sensor, aim, scanline, None);
    }
    assert!(gun.sensor.next_deadline().is_none());
    assert_eq!(ControllerDevice::Xg1(gun).direction_levels(), 0xE);
    gun.levels = Xg1Levels::new(Some(aim), true).unwrap();
    assert_eq!(ControllerDevice::Xg1(gun).direction_levels(), 0xF);
    assert!(ControllerDevice::Xg1(gun).trigger_level());

    gun.sensor.begin_field();
    line(&mut gun.sensor, aim, 131, Some(2 * 128));
    assert_eq!(gun.sensor.next_deadline(), Some(row + 171));
    for (clock, high) in [(170, true), (171, false), (180, false)] {
        gun.sensor.advance_to(row + clock);
        assert_eq!(ControllerDevice::Xg1(gun).trigger_level(), high);
    }
    let mut restored = gun;
    for (clock, high) in [(204, false), (205, true)] {
        for unit in [&mut gun, &mut restored] {
            unit.sensor.advance_to(row + clock);
            assert_eq!(ControllerDevice::Xg1(*unit).trigger_level(), high);
        }
        assert_eq!(gun, restored);
    }

    line(&mut gun.sensor, aim, 132, Some(2 * 128));
    assert!(
        gun.sensor.next_deadline().is_none(),
        "one qualification per field"
    );
}

#[test]
fn xg1_calibrated_coordinate_rolls_into_next_line() {
    let aim = Xg1Levels::aim_from_axes([50_199, 0]);
    assert_eq!(aim, [200, 128]);
    let mut sensor = Xg1Sensor::IDLE;
    line(&mut sensor, aim, 131, Some(2 * 200));
    assert_eq!(sensor.next_deadline(), Some(132 * 228 + 15));
}

#[test]
fn xg1_aim_covers_the_reference_range_only() {
    assert_eq!(Xg1Levels::aim_from_axes([i32::MIN / 256; 2]), [34, 8]);
    assert_eq!(Xg1Levels::aim_from_axes([i32::MAX / 256; 2]), [222, 248]);
    for aim in [[34, 8], [222, 248]] {
        assert!(Xg1Levels::new(Some(aim), false).is_some());
    }
    for aim in [[33, 128], [223, 128], [128, 7], [128, 249]] {
        assert!(Xg1Levels::new(Some(aim), false).is_none());
    }
}

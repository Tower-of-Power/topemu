// SPDX-License-Identifier: MPL-2.0

use crate::controller::ControllerDevice;

use super::{trackball::Trackball, xg1::Xg1};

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

#[test]
fn xg1_sensor_is_independent_and_restores_mid_pulse() {
    let mut gun = Xg1::default();
    let mut colors = [0; 376];
    let row = 131 * 228;
    for line in 130..=132 {
        gun.observe_row(u64::from(line) * 228, line, &colors);
    }
    assert!(gun.next_deadline().is_none());
    assert_eq!(ControllerDevice::Xg1(gun).direction_levels(), 0xE);
    gun.set_trigger(true);
    assert_eq!(ControllerDevice::Xg1(gun).direction_levels(), 0xF);
    assert!(ControllerDevice::Xg1(gun).trigger_level());

    gun.begin_field();
    colors[2 * 128 - 68] = 0x0F;
    gun.observe_row(row, 131, &colors);
    assert_eq!(gun.next_deadline(), Some(row + 171));
    for (clock, high) in [(170, true), (171, false), (180, false)] {
        gun.advance_to(row + clock);
        assert_eq!(ControllerDevice::Xg1(gun).trigger_level(), high);
    }
    let mut restored = Xg1::from_state(gun.state());
    for (clock, high) in [(204, false), (205, true)] {
        for unit in [&mut gun, &mut restored] {
            unit.advance_to(row + clock);
            assert_eq!(ControllerDevice::Xg1(*unit).trigger_level(), high);
        }
        assert_eq!(gun.state(), restored.state());
    }

    gun.observe_row(row + 228, 132, &[0xFF; 376]);
    assert!(gun.next_deadline().is_none(), "one qualification per field");
}

#[test]
fn xg1_calibrated_coordinate_rolls_into_next_line() {
    let mut gun = Xg1::default();
    gun.set_aim(Some([50_199, 0])); // Q16 aim at X=200, Y=128.
    let mut colors = [0; 376];
    colors[2 * 200 - 68] = 0x0F;
    gun.observe_row(131 * 228, 131, &colors);
    assert_eq!(gun.next_deadline(), Some(132 * 228 + 15));

    let mut offscreen = Xg1::default();
    offscreen.set_aim(None);
    offscreen.observe_row(131 * 228, 131, &colors);
    assert!(offscreen.next_deadline().is_none());
}

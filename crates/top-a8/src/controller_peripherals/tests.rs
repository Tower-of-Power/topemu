// SPDX-License-Identifier: MPL-2.0

use crate::controller::{ControllerDevice, PotDrive};

use super::{
    amiga_mouse::AmigaMouse,
    cx85::{Cx85, Cx85Key},
    koalapad::KoalaPad,
    nominal_pot,
    st_mouse::StMouse,
    trackball::Trackball,
    xg1::Xg1,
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

#[test]
fn st_mouse_independent_encoder_deadlines_and_restore() {
    let mut mouse = StMouse::default();
    mouse.queue_motion(0, 4 * STEP, -STEP);
    for (tick, next, levels) in [(63, 64, 0xF), (64, 149, 0xD), (149, 256, 0xC)] {
        mouse.advance_to(tick);
        assert_eq!(mouse.direction_levels(), levels);
        assert_eq!(mouse.next_deadline(), Some(next));
    }
    mouse.advance_to(150);
    let mut restored = StMouse::from_state(mouse.state());
    for (tick, levels) in [(256, 8), (277, 0xA), (533, 0xB), (534, 0xB)] {
        for unit in [&mut mouse, &mut restored] {
            unit.advance_to(tick);
            assert_eq!(ControllerDevice::StMouse(*unit).direction_levels(), levels);
        }
        assert_eq!(restored.state(), mouse.state());
    }

    let mut fast = StMouse::default();
    fast.queue_motion(0, 300 * STEP, 0);
    assert_eq!(fast.next_deadline(), Some(1));
    fast.advance_to(1);
    assert_eq!(fast.next_deadline(), Some(2));
    fast.advance_to(2);
    assert_eq!(fast.direction_levels(), 0xC);

    let mut fractional = StMouse::default();
    fractional.queue_motion(0, STEP / 2, 0);
    assert_eq!(fractional.next_deadline(), Some(256));
    fractional.advance_to(256);
    assert_eq!(fractional.direction_levels(), 0xF);
    fractional.queue_motion(300, STEP / 2, 0);
    assert_eq!(fractional.next_deadline(), Some(512));
    fractional.advance_to(512);
    assert_eq!(fractional.direction_levels(), 0xD);
}

#[test]
fn amiga_mouse_wiring_buttons_and_restore() {
    let mut mouse = AmigaMouse::default();
    let open = [PotDrive::Open; 2];
    assert_eq!(ControllerDevice::AmigaMouse(mouse).pot_drives(), open);
    mouse.set_right(false);
    assert_eq!(mouse.pot_drives(), open);
    mouse.queue_motion(0, 4 * STEP, -STEP);
    mouse.advance_to(64);
    assert_eq!(mouse.direction_levels(), 0xD);
    mouse.set_left(true);
    mouse.set_right(true);
    let device = ControllerDevice::AmigaMouse(mouse);
    assert_eq!(device.direction_levels(), 0xD);
    assert!(!device.trigger_level());
    assert_eq!(device.pot_drives(), [nominal_pot(1), PotDrive::Open]);
    mouse.advance_to(149);
    assert_eq!(mouse.direction_levels(), 5);
    mouse.advance_to(256);
    assert_eq!(mouse.direction_levels(), 1);
    let mut restored = AmigaMouse::from_state(mouse.state());
    for (tick, levels) in [(277, 3), (533, 0xB)] {
        for unit in [&mut mouse, &mut restored] {
            unit.set_left(false);
            unit.set_right(false);
            unit.advance_to(tick);
            assert_eq!(unit.direction_levels(), levels);
            assert!(unit.trigger_level());
            assert_eq!(unit.pot_drives(), [nominal_pot(228), PotDrive::Open]);
        }
        assert_eq!(restored.state(), mouse.state());
    }
}

#[test]
fn cx85_holds_data_through_release_and_overlapping_keys() {
    let mut pad = Cx85::default();
    let device = ControllerDevice::Cx85(pad);
    assert_eq!(device.direction_levels(), 0xF);
    assert_eq!(device.pot_drives(), [PotDrive::Open; 2]);
    assert!(device.trigger_level());

    for (key, pressed, levels, count) in [
        (Cx85Key::Zero, true, 0xC, 1),
        (Cx85Key::Zero, false, 0xC, 1),
        (Cx85Key::Escape, true, 0xC, 228),
        (Cx85Key::Yes, true, 8, 1),
        (Cx85Key::Escape, false, 8, 1),
    ] {
        pad.set_key(key, pressed);
        pad = Cx85::from_state(pad.state());
        let device = ControllerDevice::Cx85(pad);
        assert_eq!(device.direction_levels(), levels);
        assert_eq!(device.pot_drives(), [PotDrive::Open, nominal_pot(count)]);
        assert_eq!(device.trigger_level(), !pressed);
    }
}

#[test]
fn koalapad_transfer_and_independent_buttons() {
    let mut pad = KoalaPad::default();
    for (point, counts) in [
        (Some([0, STEP]), [1, 228]),
        (Some([STEP / 2; 2]), [114, 114]),
        (Some([STEP, 0]), [228, 1]),
        (Some([STEP / 2; 2]), [114, 114]),
        (None, [1, 1]),
        (Some([STEP / 2; 2]), [1, 1]),
        (Some([STEP / 4, STEP * 3 / 4]), [57, 171]),
        (Some([STEP / 8, STEP * 3 / 4]), [29, 171]),
    ] {
        pad.set_contact(point);
        pad = KoalaPad::from_state(pad.state());
        assert_eq!(
            ControllerDevice::KoalaPad(pad).pot_drives(),
            counts.map(nominal_pot)
        );
    }
    for (left, right, levels) in [(true, false, 0xB), (false, true, 7), (true, true, 3)] {
        pad.set_buttons(left, right);
        let device = ControllerDevice::KoalaPad(pad);
        assert_eq!(device.direction_levels(), levels);
        assert!(device.trigger_level());
        assert_eq!(device.pot_drives(), [nominal_pot(29), nominal_pot(171)]);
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

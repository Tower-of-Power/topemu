// SPDX-License-Identifier: MPL-2.0
//! JAMMA controls. Cabinet actions 0..7 match the switch byte, followed
//! by the start contacts. The board test key is separate from JAMMA test.
use top_host_api::controls::{Axis, ControlKind, ControlSpec, DeviceControls, Hint, Rest, Side};

const fn action(key: &'static str, label: &'static str, bit: u8, hint: Hint) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Action {
            bit,
            latching: false,
        },
        hint,
    }
}
const BUTTONS: &[ControlSpec] = &[
    action("up", "Up", 0, Hint::Pad(4)),
    action("down", "Down", 1, Hint::Pad(5)),
    action("left", "Left", 2, Hint::Pad(6)),
    action("right", "Right", 3, Hint::Pad(7)),
    action("b1", "Button 1", 4, Hint::Pad(0)),
    action("b2", "Button 2", 5, Hint::Pad(8)),
    action("b3", "Button 3", 6, Hint::Pad(1)),
    action("b4", "Button 4", 7, Hint::Pad(9)),
    action("b5", "Button 5", 8, Hint::Pad(10)),
    action("b6", "Button 6", 9, Hint::Pad(11)),
];
const fn player(key: &'static str) -> DeviceControls {
    DeviceControls {
        key,
        controls: BUTTONS,
        motors: &[],
    }
}
pub static ARCADE_P1: DeviceControls = player("arcade-p1");
pub static ARCADE_P2: DeviceControls = player("arcade-p2");
pub static ARCADE_P3: DeviceControls = player("arcade-p3");
pub static ARCADE_P4: DeviceControls = player("arcade-p4");
pub const BOARD_TEST: u8 = 16;

const fn axis(
    key: &'static str,
    label: &'static str,
    slot: u8,
    rest: i32,
    travel: Option<u16>,
    hint: Hint,
) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low: 0,
            high: 255,
            rest: Rest::Springs(rest),
            travel,
        },
        hint,
    }
}

/// Counts that the wheel turns in one field: 8 fields from the centre to a
/// stop. Rad Mobile drops a reading more than 64 counts from the last one it
/// took, and this leaves room for a program that reads in every third field.
const WHEEL_TRAVEL: u16 = 16;

pub static DRIVING: DeviceControls = DeviceControls {
    key: "arcade-driving",
    controls: &[
        axis(
            "steering",
            "Steering",
            0,
            128,
            Some(WHEEL_TRAVEL),
            Hint::Stick {
                index: 0,
                axis: Axis::X,
            },
        ),
        axis(
            "accelerator",
            "Accelerator",
            1,
            0,
            None,
            Hint::Trigger(Side::Right),
        ),
        axis("brake", "Brake", 2, 0, None, Hint::Trigger(Side::Left)),
        action("lights", "Lights", 4, Hint::Pad(0)),
        action("wiper", "Wiper", 5, Hint::Pad(8)),
    ],
    motors: &[],
};

const fn yoke(key: &'static str, label: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low: 0x10,
            high: 0xf0,
            rest: Rest::Springs(0x80),
            travel: None,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

/// The handlebar of Paperboy, with the values of its two potentiometers.
/// X grows to the right, Y grows when the player pulls.
pub static YOKE: DeviceControls = DeviceControls {
    key: "arcade-yoke",
    controls: &[
        yoke("x", "Turn", 0, Axis::X),
        yoke("y", "Tilt", 1, Axis::Y),
        action("b1", "Left button", 4, Hint::Pad(0)),
        action("b2", "Right button", 5, Hint::Pad(8)),
    ],
    motors: &[],
};
/// The wheel turns while the host control is away from its rest, and its speed
/// grows with the distance.
const FREE_WHEEL: ControlSpec = ControlSpec {
    key: "wheel",
    label: "Steering wheel",
    kind: ControlKind::Absolute {
        slot: 0,
        low: 1,
        high: 255,
        rest: Rest::Springs(128),
        travel: Some(32),
    },
    hint: Hint::Stick {
        index: 0,
        axis: Axis::X,
    },
};
const PEDAL: ControlSpec = ControlSpec {
    key: "pedal",
    label: "Accelerator",
    kind: ControlKind::Absolute {
        slot: 1,
        low: 0,
        high: 0x3f,
        rest: Rest::Springs(0),
        travel: None,
    },
    hint: Hint::Trigger(Side::Right),
};
const fn steering_wheel(key: &'static str) -> DeviceControls {
    DeviceControls {
        key,
        controls: &[FREE_WHEEL, PEDAL],
        motors: &[],
    }
}
/// The drivers of Super Sprint and Championship Sprint, from left to right.
pub static WHEELS: [DeviceControls; 3] = [
    steering_wheel("arcade-wheel-p1"),
    steering_wheel("arcade-wheel-p2"),
    steering_wheel("arcade-wheel-p3"),
];
/// The driver's seat of APB.
pub static POLICE_CAR: DeviceControls = DeviceControls {
    key: "arcade-apb",
    controls: &[
        FREE_WHEEL,
        PEDAL,
        action("b1", "Gun", 4, Hint::Pad(0)),
        action("b2", "Siren", 5, Hint::Pad(8)),
    ],
    motors: &[],
};

const fn stick(key: &'static str, label: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low: 1,
            high: 255,
            rest: Rest::Springs(128),
            travel: None,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

/// The stick of 720 Degrees turns to the side to which the host control
/// points, and stays there when the host control returns to its centre.
pub static STICK: DeviceControls = DeviceControls {
    key: "arcade-720",
    controls: &[
        stick("x", "Direction X", 0, Axis::X),
        stick("y", "Direction Y", 1, Axis::Y),
        action("b1", "Jump", 4, Hint::Pad(0)),
        action("b2", "Kick", 5, Hint::Pad(8)),
    ],
    motors: &[],
};
pub static ARCADE_CABINET: DeviceControls = DeviceControls {
    key: "arcade-cabinet",
    controls: &[
        action("coin1", "Coin 1", 0, Hint::Starts(2)),
        action("coin2", "Coin 2", 1, Hint::None),
        action("coin3", "Coin 3", 2, Hint::None),
        action("coin4", "Coin 4", 3, Hint::None),
        action("service", "Service", 4, Hint::None),
        action("service2", "Service 2", 5, Hint::None),
        action("test", "Test", 6, Hint::None),
        action("tilt", "Tilt", 7, Hint::None),
        action("start1", "Start 1", 8, Hint::Starts(3)),
        action("start2", "Start 2", 9, Hint::None),
        action("start3", "Start 3", 10, Hint::None),
        action("start4", "Start 4", 11, Hint::None),
        action("board-test", "Board test", BOARD_TEST, Hint::None),
    ],
    motors: &[],
};

pub(super) fn pad(buttons: u16) -> u16 {
    let mut bits = 0;
    for control in ARCADE_P1.controls {
        if let (Hint::Pad(id), ControlKind::Action { bit, .. }) = (control.hint, control.kind)
            && buttons & (1 << id) != 0
        {
            bits |= 1 << bit;
        }
    }
    if buttons & 8 != 0 {
        bits |= top_core::arcade::PlayerInput::START;
    }
    bits
}

pub(crate) fn controls(path: top_host_api::DevicePath) -> Option<&'static DeviceControls> {
    use top_host_api::DevicePath;
    if path == DevicePath::CONSOLE {
        Some(&ARCADE_CABINET)
    } else if path == DevicePath::port(0) {
        Some(&ARCADE_P1)
    } else if path == DevicePath::port(1) {
        Some(&ARCADE_P2)
    } else {
        None
    }
}

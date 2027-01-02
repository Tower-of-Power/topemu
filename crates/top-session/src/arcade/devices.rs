// SPDX-License-Identifier: MPL-2.0
//! JAMMA controls. Cabinet actions 0..7 match the switch byte, followed
//! by the start contacts. The board test key is separate from JAMMA test.
use top_host_api::{
    controls::{Axis, ControlKind, ControlSpec, DeviceControls, Hint, Rest, Side},
    keys::{Cap, DeviceKeys, KeySize, KeySpec},
};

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
        action("b1", "Kick", 4, Hint::Pad(0)),
        action("b2", "Jump", 5, Hint::Pad(8)),
    ],
    motors: &[],
};

const fn tile(code: u8, key: &'static str, label: &'static str, usage: u16) -> KeySpec {
    KeySpec {
        code,
        key,
        label,
        usage: [usage, 0],
        hint: Hint::None,
        quick: true,
        modifier: false,
    }
}
const fn cap(mark: &'static str, code: u8, width: u8) -> Cap {
    Cap::Key { mark, code, width }
}
/// The Mahjong panel: fourteen tiles and five calls. Start belongs to the
/// cabinet. A code is the bit of the key in `psikyo_sh2::MAHJONG_KEYS`.
///
/// The letters of the tiles are default keys of the joysticks or shortcuts of
/// the desktop. The tiles start at the key 1 of the host instead and go on
/// right of P and L.
pub static MAHJONG_PANEL: DeviceKeys = DeviceKeys {
    key: "arcade-mahjong",
    size: KeySize::Wide,
    rows: &[
        &[
            cap("A", 0, 4),
            cap("B", 1, 4),
            cap("C", 2, 4),
            cap("D", 3, 4),
            cap("E", 4, 4),
            cap("F", 5, 4),
            cap("G", 6, 4),
            cap("H", 7, 4),
            cap("I", 8, 4),
            cap("J", 9, 4),
            cap("K", 10, 4),
            cap("L", 11, 4),
            cap("M", 12, 4),
            cap("N", 13, 4),
        ],
        &[
            Cap::Gap { width: 8 },
            cap("Kan", 16, 8),
            cap("Pon", 15, 8),
            cap("Chi", 14, 8),
            cap("Reach", 17, 8),
            cap("Ron", 18, 8),
            Cap::Gap { width: 8 },
        ],
    ],
    keys: &[
        tile(0, "a", "A", 0x1e),
        tile(1, "b", "B", 0x1f),
        tile(2, "c", "C", 0x20),
        tile(3, "d", "D", 0x21),
        tile(4, "e", "E", 0x22),
        tile(5, "f", "F", 0x23),
        tile(6, "g", "G", 0x24),
        tile(7, "h", "H", 0x25),
        tile(8, "i", "I", 0x26),
        tile(9, "j", "J", 0x27),
        tile(10, "k", "K", 0x2f),
        tile(11, "l", "L", 0x30),
        tile(12, "m", "M", 0x33),
        tile(13, "n", "N", 0x34),
        tile(16, "kan", "Kan", 0x1d),
        tile(15, "pon", "Pon", 0x1b),
        tile(14, "chi", "Chi", 0x06),
        tile(17, "reach", "Reach", 0x09),
        tile(18, "ron", "Ron", 0x0a),
    ],
    characters: &[],
    serial: false,
    tap: 3,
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

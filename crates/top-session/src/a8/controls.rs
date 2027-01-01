// SPDX-License-Identifier: MPL-2.0
//! Declared XEGS contacts and paddle positions (ADR-0065).
//!
//! Paddle slots carry the calibrated positions held by the machine. The XG-1
//! takes its trigger with the aim so both describe the same sample.
//! See the controller and console module headers in `top-a8`.

use alloc::vec::Vec;
use top_core::a8::{
    A8SessionExt, ConsoleInput, ConsoleKey, ControllerChange, ControllerDevice, ControllerInput,
    Direction, GuestLevel, Joystick, Paddle, Xg1Levels,
};
use top_host_api::{
    DeviceControls, DeviceInput, DevicePath, EventError, GunGeometry, GunInput,
    controls::{ControlKind, ControlSpec, Hint, PointerRole, Rest, Surface},
};

use super::{A8Crop, A8Session};

pub const A8_EMPTY: u32 = 0;
pub const A8_JOYSTICK: u32 = 1;
pub const A8_PADDLES: u32 = 2;
pub const A8_LIGHT_GUN: u32 = 3;

pub const A8_START_BIT: u8 = 3;
pub const A8_SELECT_BIT: u8 = 2;
pub const A8_OPTION_BIT: u8 = 9;
const RESET: u8 = 16;
const B: u8 = 0;
const A: u8 = 8;
const DIRECTIONS: [(Direction, u8); 4] = [
    (Direction::Up, 4),
    (Direction::Down, 5),
    (Direction::Left, 6),
    (Direction::Right, 7),
];
const CONSOLE_KEYS: [(ConsoleKey, u8); 4] = [
    (ConsoleKey::Start, A8_START_BIT),
    (ConsoleKey::Select, A8_SELECT_BIT),
    (ConsoleKey::Option, A8_OPTION_BIT),
    (ConsoleKey::Reset, RESET),
];

pub const A8_GUN_BEAM: [u16; 2] = [188, 240];
const GUN_ORIGIN: [u16; 2] = [34, 8];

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

const fn pad(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    action(key, label, bit, Hint::Pad(bit))
}

const fn knob(key: &'static str, label: &'static str, slot: u8) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low: 255,
            high: 0,
            rest: Rest::Stays,
            travel: None,
        },
        hint: Hint::Knob,
    }
}

pub const JOYSTICK: DeviceControls = DeviceControls {
    key: "a8-joystick",
    controls: &[
        pad("up", "Up", DIRECTIONS[0].1),
        pad("down", "Down", DIRECTIONS[1].1),
        pad("left", "Left", DIRECTIONS[2].1),
        pad("right", "Right", DIRECTIONS[3].1),
        pad("trigger", "Trigger", B),
    ],
    motors: &[],
};

pub const PADDLES: DeviceControls = DeviceControls {
    key: "a8-paddles",
    controls: &[
        knob("first-knob", "First paddle", 0),
        knob("second-knob", "Second paddle", 1),
        pad("first-button", "First paddle button", B),
        pad("second-button", "Second paddle button", A),
    ],
    motors: &[],
};

pub const LIGHT_GUN: DeviceControls = DeviceControls {
    key: "a8-light-gun",
    controls: &[ControlSpec {
        key: "aim",
        label: "Aim",
        kind: ControlKind::Pointer {
            index: 0,
            role: PointerRole::Aim,
            surface: Surface::Picture,
        },
        hint: Hint::Pad(B),
    }],
    motors: &[],
};

pub const CONSOLE: DeviceControls = DeviceControls {
    key: "a8-console",
    controls: &[
        pad("start", "Start", A8_START_BIT),
        pad("select", "Select", A8_SELECT_BIT),
        pad("option", "Option", A8_OPTION_BIT),
        action("reset", "Reset", RESET, Hint::None),
    ],
    motors: &[],
};

pub(super) fn declaration(
    session: &A8Session,
    path: DevicePath,
) -> Option<&'static DeviceControls> {
    if path == DevicePath::CONSOLE {
        return Some(&CONSOLE);
    }
    if path.sockets != [0; 3] {
        return None;
    }
    match session.system.a8_port(usize::try_from(path.port).ok()?)? {
        top_core::a8::ControllerKind::Joystick => Some(&JOYSTICK),
        top_core::a8::ControllerKind::Paddles => Some(&PADDLES),
        top_core::a8::ControllerKind::LightGun => Some(&LIGHT_GUN),
        top_core::a8::ControllerKind::Empty => None,
    }
}

pub(super) fn state(session: &A8Session, path: DevicePath) -> Option<DeviceInput> {
    declaration(session, path)?;
    let mut input = DeviceInput::default();
    let mut set = |bit, down| input.actions |= u32::from(down) << bit;
    if path == DevicePath::CONSOLE {
        for ((_, bit), contact) in CONSOLE_KEYS.into_iter().zip(session.console_contacts()) {
            set(bit, contact.pressed);
        }
        set(RESET, session.system.a8_reset_pressed());
        return Some(input);
    }
    let device = session
        .system
        .a8_controller(usize::try_from(path.port).ok()?)?;
    match device {
        ControllerDevice::Joystick(_) => {
            for (direction, bit) in DIRECTIONS {
                set(bit, device.direction_levels() & (1 << direction as u8) == 0);
            }
            set(B, !device.trigger_level());
        }
        ControllerDevice::Paddles(paddles) => {
            set(B, paddles[0].pressed);
            set(A, paddles[1].pressed);
            for (axis, paddle) in input.axes.iter_mut().zip(paddles) {
                *axis = i32::from(paddle.position);
            }
        }
        // The pointer's trigger and aim travel together in a Gun sample.
        ControllerDevice::Xg1(_) => {}
        _ => return None,
    }
    Some(input)
}

impl A8Session {
    /// Console contacts whose queued release owns them at the current cut.
    #[must_use]
    pub fn boot_console_actions(&self) -> u32 {
        CONSOLE_KEYS
            .into_iter()
            .zip(self.console_contacts())
            .fold(0, |mask, ((_, bit), contact)| {
                mask | (u32::from(contact.releasing) << bit)
            })
    }
}

pub(super) fn levels(
    controls: &DeviceControls,
    path: DevicePath,
    input: DeviceInput,
    levels: &mut Vec<GuestLevel>,
) -> Result<(), EventError> {
    let pressed = |bit| input.actions & (1_u32 << bit) != 0;
    if path == DevicePath::CONSOLE {
        levels.extend(CONSOLE_KEYS.map(|(key, bit)| {
            GuestLevel::Console(ConsoleInput {
                key,
                pressed: pressed(bit),
            })
        }));
        return Ok(());
    }
    let port = u8::try_from(path.port).map_err(|_| EventError::Unsupported)?;
    let change = if controls.key == JOYSTICK.key {
        let mut stick = Joystick::default();
        for (direction, bit) in DIRECTIONS {
            stick.set_direction(direction, pressed(bit));
        }
        stick.set_trigger(pressed(B));
        ControllerChange::joystick(stick)
    } else if controls.key == PADDLES.key {
        ControllerChange::paddles([B, A].map(|bit| {
            let axis = usize::from(bit == A);
            Paddle {
                position: u8::try_from(input.axes[axis]).unwrap_or_default(),
                pressed: pressed(bit),
            }
        }))
    } else {
        return Ok(());
    };
    levels.push(GuestLevel::Controller(ControllerInput { port, change }));
    Ok(())
}

/// Colour clocks of the gun's window that `crop` hides on the left. A pointer
/// on the picture counts from the first clock it shows.
pub(super) fn gun_crop(crop: A8Crop) -> u16 {
    let first = crop.bounds(0).0.start / 2;
    u16::try_from(first)
        .unwrap_or_default()
        .saturating_sub(GUN_ORIGIN[0])
}

/// Where `crop` shows the gun's window in a picture of this size.
pub(super) fn gun_geometry(crop: A8Crop, source: [u32; 2]) -> GunGeometry {
    let [width, height] = A8_GUN_BEAM;
    let beam = [width - 2 * gun_crop(crop), height];
    let [x, y] = if crop == A8Crop::FullRaster {
        [2 * u32::from(GUN_ORIGIN[0]), u32::from(GUN_ORIGIN[1])]
    } else {
        [0, 0]
    };
    GunGeometry {
        source,
        active: [x, y, 2 * u32::from(beam[0]), u32::from(beam[1])],
        beam,
    }
}

pub(super) fn gun(port: u32, input: GunInput) -> Result<GuestLevel, EventError> {
    let place = |axis: usize, value: u16| {
        let inside = value.min(A8_GUN_BEAM[axis] - 1) + GUN_ORIGIN[axis];
        u8::try_from(inside).unwrap_or(u8::MAX)
    };
    let aim = (!input.offscreen).then(|| [place(0, input.x), place(1, input.y)]);
    let levels = Xg1Levels::new(aim, input.buttons & 1 != 0).ok_or(EventError::Unsupported)?;
    let port = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
    Ok(GuestLevel::Controller(ControllerInput {
        port,
        change: ControllerChange::light_gun(levels),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_are_valid() {
        for device in [JOYSTICK, PADDLES, LIGHT_GUN, CONSOLE] {
            assert_eq!(device.validate(), Ok(()), "{}", device.key);
        }
    }

    #[test]
    fn the_gun_aim_lands_inside_the_beam() {
        let input = GunInput {
            x: 0,
            y: 500,
            offscreen: false,
            buttons: 1,
        };
        let report = |port, aim, trigger| {
            GuestLevel::Controller(ControllerInput {
                port,
                change: ControllerChange::light_gun(Xg1Levels::new(aim, trigger).unwrap()),
            })
        };
        assert_eq!(gun(1, input), Ok(report(1, Some([34, 247]), true)));
        assert_eq!(gun(0, GunInput::default()), Ok(report(0, None, false)));
    }
}

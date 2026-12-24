// SPDX-License-Identifier: MPL-2.0
//! The declared controls of the console (ADR-0065, ADR-0047 §9).
//!
//! | Path | Device | Controls |
//! | --- | --- | --- |
//! | Port 0, port 1 | Player control unit 1, 2 | HORIZONTAL, VERTICAL, ENGLISH, RESET |
//! | Console | Master control unit | SPEED, CENTER |
//!
//! A key, a bit and a slot never change meaning: movies and settings rely on
//! them. The values are the 16-bit knob positions that the machine keeps in
//! its own state, so nothing is scaled on the way.

use alloc::vec::Vec;

use top_core::{
    System,
    odyssey::{Control, Odyssey, OdysseyExt, Player},
};
use top_host_api::{
    ControlError, DeviceInput, DevicePath, EventError, PortDevice, PortSet,
    controls::{AXES, Axis, ControlKind, ControlSpec, DeviceControls, Hint, Rest},
};

use super::OdysseySession;

/// The only unit that fits a player connector.
pub const PLAYER_UNIT: u32 = 1;

const RESET: u8 = 0;
const HORIZONTAL: u8 = 0;
const VERTICAL: u8 = 1;
const ENGLISH: u8 = 2;
const SPEED: u8 = 0;
const CENTER: u8 = 1;

/// A knob over its whole travel. It stays where the player leaves it.
const fn knob(key: &'static str, label: &'static str, slot: u8, hint: Hint) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low: 0,
            high: u16::MAX as i32,
            rest: Rest::Stays,
        },
        hint,
    }
}

const fn stick(index: u8, axis: Axis) -> Hint {
    Hint::Stick { index, axis }
}

/// A player control unit. Position 0 is the left edge, the top edge and the
/// low end of the ENGLISH voltage.
pub const PLAYER_CONTROLS: DeviceControls = DeviceControls {
    key: "odyssey-control",
    controls: &[
        ControlSpec {
            key: "reset",
            label: "Reset",
            kind: ControlKind::Action {
                bit: RESET,
                latching: false,
            },
            hint: Hint::Pad(0),
        },
        knob("horizontal", "Horizontal", HORIZONTAL, stick(0, Axis::X)),
        knob("vertical", "Vertical", VERTICAL, stick(0, Axis::Y)),
        knob("english", "English", ENGLISH, stick(1, Axis::Y)),
    ],
    motors: &[],
};

/// The knobs of the console. Position 0 is the fastest ball and the left.
pub const CONSOLE_CONTROLS: DeviceControls = DeviceControls {
    key: "odyssey-console",
    controls: &[
        knob("speed", "Speed", SPEED, Hint::Knob),
        knob("center", "Center", CENTER, Hint::Knob),
    ],
    motors: &[],
};

pub(super) const PATHS: [DevicePath; 3] = [
    DevicePath::port(0),
    DevicePath::port(1),
    DevicePath::CONSOLE,
];

pub(super) fn devices() -> Vec<PortDevice> {
    [PortDevice {
        id: PLAYER_UNIT,
        label: "Player Control Unit".into(),
    }]
    .into()
}

fn player(path: DevicePath) -> Option<Player> {
    [Player::One, Player::Two]
        .into_iter()
        .zip(PATHS)
        .find_map(|(player, at)| (at == path).then_some(player))
}

/// Set every level of the device at `path` from a sample that was checked
/// against its declaration.
pub(super) fn apply(
    system: &mut System<Odyssey>,
    path: DevicePath,
    input: &DeviceInput,
) -> Result<(), EventError> {
    let at =
        |slot: u8| u16::try_from(input.axes[usize::from(slot)]).map_err(|_| EventError::Refused);
    let done = if let Some(player) = player(path) {
        let knobs = [
            (Control::Horizontal, at(HORIZONTAL)?),
            (Control::Vertical, at(VERTICAL)?),
            (Control::English, at(ENGLISH)?),
        ];
        let reset = input.actions & (1 << RESET) != 0;
        knobs
            .into_iter()
            .try_for_each(|(knob, position)| system.odyssey_set_knob(player, knob, position))
            .and_then(|()| system.odyssey_set_reset(player, reset))
    } else if path == DevicePath::CONSOLE {
        let (speed, center) = (at(SPEED)?, at(CENTER)?);
        system
            .odyssey_set_speed(speed)
            .and_then(|()| system.odyssey_set_center(center))
    } else {
        return Err(EventError::Unsupported);
    };
    // Only a provisional machine refuses, and it refuses the first change.
    done.map_err(|_| EventError::Refused)
}

impl PortSet for OdysseySession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(PLAYER_UNIT)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if player(path).is_some() {
            Some(&PLAYER_CONTROLS)
        } else {
            (path == DevicePath::CONSOLE).then_some(&CONSOLE_CONTROLS)
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let board = self.system.machine().board();
        let mut axes = [0; AXES];
        let mut actions = 0;
        let mut set = |slot: u8, position: u16| axes[usize::from(slot)] = i32::from(position);
        if let Some(player) = player(path) {
            let unit = board.players[player.index()];
            set(HORIZONTAL, unit.horizontal);
            set(VERTICAL, unit.vertical);
            set(ENGLISH, unit.english);
            actions = u32::from(unit.reset) << RESET;
        } else if path == DevicePath::CONSOLE {
            set(SPEED, board.panel.speed);
            set(CENTER, board.panel.center);
        } else {
            return None;
        }
        Some(DeviceInput { actions, axes })
    }
}

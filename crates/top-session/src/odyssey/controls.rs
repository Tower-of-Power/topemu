// SPDX-License-Identifier: MPL-2.0
//! The declared controls of the console (ADR-0065, ADR-0047 §9).
//!
//! | Path | Device | Controls |
//! | --- | --- | --- |
//! | Port 0, port 1 | Player control unit 1, 2 | HORIZONTAL, VERTICAL, ENGLISH, RESET |
//! | Console | Master control unit | SPEED, CENTER |
//! | Port 2 | Rifle on the accessory jack | Trigger, pump, light |
//!
//! A key, a bit and a slot never change meaning: movies and settings rely on
//! them. The values are the 16-bit knob positions that the machine keeps in
//! its own state, so nothing is scaled on the way.
//!
//! The rifle is plugged in or not for a whole power cycle (`Config::rifle`).
//! The jack is always there, so port 2 always offers the rifle, and holds no
//! device without it. The rifle measures light and gives no position. The front
//! end supplies the light of the picture where the player aims, in the same
//! sample as the trigger.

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
/// The rifle on the accessory jack.
pub const RIFLE_UNIT: u32 = 2;

const RESET: u8 = 0;
const HORIZONTAL: u8 = 0;
const VERTICAL: u8 = 1;
const ENGLISH: u8 = 2;
const SPEED: u8 = 0;
const CENTER: u8 = 1;
const TRIGGER: u8 = 0;
const PUMP: u8 = 1;
const LIGHT: u8 = 0;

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
            travel: None,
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
        action("reset", "Reset", RESET),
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

const fn action(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Action {
            bit,
            latching: false,
        },
        hint: Hint::Pad(bit),
    }
}

/// The rifle. It fires when the trigger goes from off to on, with the light of
/// that sample; the pump brings the target back.
pub const RIFLE_CONTROLS: DeviceControls = DeviceControls {
    key: "odyssey-rifle",
    controls: &[
        action("trigger", "Trigger", TRIGGER),
        action("pump", "Pump", PUMP),
        ControlSpec {
            key: "light",
            label: "Light",
            kind: ControlKind::Absolute {
                slot: LIGHT,
                low: 0,
                high: u16::MAX as i32,
                rest: Rest::Springs(0),
                travel: None,
            },
            hint: Hint::Light,
        },
    ],
    motors: &[],
};

const PLAYERS: [DevicePath; 2] = [DevicePath::port(0), DevicePath::port(1)];
const JACK: DevicePath = DevicePath::port(2);
const PATHS: [DevicePath; 4] = [PLAYERS[0], PLAYERS[1], DevicePath::CONSOLE, JACK];

/// What fits each port: the two player connectors, then the accessory jack.
pub(super) fn devices() -> [Vec<PortDevice>; 3] {
    let one = |id, label: &str| {
        Vec::from([PortDevice {
            id,
            label: label.into(),
        }])
    };
    let unit = || one(PLAYER_UNIT, "Player Control Unit");
    [unit(), unit(), one(RIFLE_UNIT, "Rifle")]
}

fn player(path: DevicePath) -> Option<Player> {
    [Player::One, Player::Two]
        .into_iter()
        .zip(PLAYERS)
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
    } else if path == JACK {
        let held = |bit: u8| input.actions & (1 << bit) != 0;
        system
            .odyssey_set_rifle(held(TRIGGER), held(PUMP), at(LIGHT)?)
            .map(|_| ())
    } else {
        return Err(EventError::Unsupported);
    };
    // Only a provisional machine refuses, and it refuses the first change.
    done.map_err(|_| EventError::Refused)
}

impl OdysseySession {
    /// Leave every control where it is over the power switch.
    pub(super) fn carry_controls(&self, system: &mut System<Odyssey>) -> Result<(), EventError> {
        for path in PATHS {
            let Some(input) = self.device_state(path) else {
                continue;
            };
            if path == JACK {
                // A trigger that stays pulled is not a new shot. In the dark
                // none counts.
                let dark = DeviceInput {
                    axes: [0; AXES],
                    ..input
                };
                apply(system, path, &dark)?;
            }
            apply(system, path, &input)?;
        }
        Ok(())
    }
}

impl PortSet for OdysseySession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        let port = usize::try_from(port).ok();
        port.and_then(|port| self.devices.get(port))
            .map_or(&[], Vec::as_slice)
    }

    fn device(&self, port: u32) -> Option<u32> {
        match port {
            0 | 1 => Some(PLAYER_UNIT),
            2 => self.config().rifle.then_some(RIFLE_UNIT),
            _ => None,
        }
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
        } else if path == JACK {
            self.config().rifle.then_some(&RIFLE_CONTROLS)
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
        } else if path == JACK && self.config().rifle {
            set(LIGHT, board.rifle.light);
            actions =
                u32::from(board.rifle.trigger) << TRIGGER | u32::from(board.rifle.pump) << PUMP;
        } else {
            return None;
        }
        Some(DeviceInput { actions, axes })
    }
}
